//! Charts that are in no file, or not yet: the small pictures of the kinds
//! there are, and how a chart would look before it is put in.

use crate::drawing::TextSystemFonts;
use crate::drawing::page::render_image;
use crate::drawing::window::{ShapePictures, ShapeScreen};
use crate::fonts::FontBook;
use crate::layout::PX_PER_PT;
use crate::shape_draw::ShapeCanvas as _;
use crate::sheet_draw::SheetNumerals;
use gpui_kit::{App, Pixels, Point, RenderImage, Window, WindowTextSystem};
use kernova_chart::model::{
    AxisKind, AxisLabels, Categories, Kind, Look, Name, Numbers, ParentLabels,
};
use kernova_chart::{Chart, ChartKind, Env, Family, Phrases, Picture, Table};
use kernova_drawing::canvas::{Font, Fonts, TextSize};
use kernova_drawing::raster::RasterCanvas;
use kernova_drawing::{Affine, Color, NoPictures, Palette, Scene, ThemeColors};
use std::rc::Rc;
use std::sync::Arc;

/// Lays a chart out whose data is filled in, at a size in points. `family`
/// is the theme's body fonts, Latin and East Asian.
pub(crate) fn lay_out(
    chart: &Chart,
    size: (f32, f32),
    palette: &Palette,
    family: (&str, &str),
    fonts: &FontBook,
    text_system: &WindowTextSystem,
) -> Picture {
    let env = Env {
        fonts: &TextSystemFonts { fonts, text_system },
        numerals: &SheetNumerals {
            from_1904: chart.date1904,
        },
        family: family.0,
        east_asian: family.1,
        phrases: &Phrases::chinese(),
        palette,
    };
    chart.lay_out(size.0, size.1, &env)
}

/// A chart laid out to be shown outside a file.
#[derive(Clone)]
pub struct ChartSketch {
    picture: Rc<Picture>,
    palette: Palette,
    /// In points.
    size: (f32, f32),
}

impl ChartSketch {
    /// Lays out a chart whose data is filled in, `size` pixels large at
    /// 100%.
    pub fn new(
        chart: &Chart,
        size: (f32, f32),
        palette: &Palette,
        family: (&str, &str),
        fonts: &FontBook,
        text_system: &WindowTextSystem,
    ) -> Self {
        let size = (size.0 / PX_PER_PT, size.1 / PX_PER_PT);
        ChartSketch {
            picture: Rc::new(lay_out(chart, size, palette, family, fonts, text_system)),
            palette: *palette,
            size,
        }
    }

    /// The chart as it is laid out.
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    /// Its size in pixels at 100%.
    pub fn size(&self) -> (f32, f32) {
        (self.size.0 * PX_PER_PT, self.size.1 * PX_PER_PT)
    }

    /// Draws it with its top left corner at `origin`, `zoom` times its
    /// size. Pictures its parts are filled with are left out.
    pub fn paint(
        &self,
        origin: Point<Pixels>,
        zoom: f32,
        fonts: &FontBook,
        window: &mut Window,
        cx: &mut App,
    ) {
        let pictures = ShapePictures::default();
        let mut screen = ShapeScreen::new(origin, zoom * PX_PER_PT, fonts, &pictures, window, cx);
        let scene = Scene {
            palette: &self.palette,
            pictures: &NoPictures,
            kept: None,
        };
        self.picture.draw(screen.canvas(), &scene);
    }
}

/// For charts without any text.
struct NoFonts;

impl Fonts for NoFonts {
    fn measure(&self, _: &str, _: &Font) -> TextSize {
        TextSize::default()
    }
}

/// The colours of small pictures: the accents of a theme, on what they lie
/// on in the window.
pub fn tile_palette(colors: &ThemeColors, ink: Color, surface: Color) -> Palette {
    ThemeColors {
        dark1: ink,
        light1: surface,
        ..*colors
    }
    .palette(false)
}

/// A small picture of a kind of chart, `size` points large with `scale`
/// dots to the point: some example data and nothing around it.
pub fn chart_tile(
    kind: ChartKind,
    palette: &Palette,
    (width, height): (f32, f32),
    scale: f32,
) -> Option<Arc<RenderImage>> {
    // Room for half a thick line or a marker at the edge.
    const EDGE: f32 = 1.5;
    let chart = tile_chart(kind);
    let env = Env {
        fonts: &NoFonts,
        numerals: &SheetNumerals {
            from_1904: chart.date1904,
        },
        family: "",
        east_asian: "",
        phrases: &Phrases::chinese(),
        palette,
    };
    let picture = chart.lay_out(width - 2.0 * EDGE, height - 2.0 * EDGE, &env);
    let dots = |points: f32| (points * scale).round().max(1.0) as u32;
    let to_dots = Affine([scale, 0.0, 0.0, scale, EDGE * scale, EDGE * scale]);
    let mut canvas = RasterCanvas::new(dots(width), dots(height), to_dots)?;
    let scene = Scene {
        palette,
        pictures: &NoPictures,
        kept: None,
    };
    picture.draw(&mut canvas, &scene);
    render_image(&canvas.finish()?)
}

/// Data that shows best, so small, what a kind is.
fn tile_table(kind: ChartKind) -> Table {
    let rows: &[&[f64]] = match kind.family() {
        Family::Column | Family::Bar => &[&[4.3, 2.5, 3.5], &[2.4, 4.4, 1.8]],
        Family::Line => &[&[4.3, 2.5, 3.5, 4.5], &[2.4, 4.4, 1.8, 2.8]],
        Family::Area => &[&[4.4, 3.4, 4.7, 4.2], &[1.6, 2.6, 2.0, 3.2]],
        Family::Combo if kind == ChartKind::AreaColumn => {
            &[&[4.7, 3.9, 4.3, 4.9], &[2.2, 3.4, 2.5, 3.8]]
        }
        Family::Combo => &[&[2.2, 3.1, 2.6, 3.9], &[4.4, 3.8, 4.8, 4.6]],
        Family::Radar => &[&[4.8, 3.0, 4.2, 2.2, 4.4], &[2.4, 4.6, 2.8, 4.7, 1.8]],
        Family::BoxWhisker => &[
            &[4.0, 5.0, 6.0, 7.5, 9.0],
            &[6.0, 8.0, 9.0, 10.0, 12.0],
            &[2.0, 3.0, 5.0, 6.0, 8.0],
        ],
        _ => return Table::sample(kind, &Phrases::chinese()),
    };
    let points = match kind.family() {
        Family::BoxWhisker => 0,
        _ => rows[0].len(),
    };
    let series = rows.iter().map(|row| {
        let values = Numbers::new(row.iter().copied());
        (Name::default(), values)
    });
    Table {
        categories: Categories::names((0..points).map(|_| "")),
        series: series.collect(),
    }
}

/// The example chart of a kind, without its title, legend, labels and axes,
/// and its lines as thin as a small picture needs them.
fn tile_chart(kind: ChartKind) -> Chart {
    const LINE: i64 = 12_700 * 7 / 4;
    const MARKER: f32 = 4.5;
    let mut chart = Chart::new(kind, &tile_table(kind), 9.0);
    chart.title = None;
    chart.legend = None;
    chart.area = Look::nothing();
    for group in &mut chart.groups {
        group.labels = None;
        match &mut group.kind {
            Kind::Treemap { parents } => *parents = ParentLabels::None,
            Kind::Boxes(boxes) => boxes.mean_marker = false,
            _ => {}
        }
        for series in &mut group.series {
            series.labels = None;
            series.marker.size = Some(MARKER);
            if let Some(line) = &mut series.look.line {
                line.width = line.width.min(LINE);
            }
        }
    }
    let radial = kind.family() == Family::Radar;
    let solid = kind.family() == Family::Surface;
    for axis in &mut chart.axes {
        axis.labels = AxisLabels::None;
        axis.deleted = !radial;
        axis.minor_gridlines = None;
        if radial {
            // One ring around it all.
            axis.look = Look::nothing();
            axis.max = Some(5.0);
            axis.major = Some(5.0);
        } else {
            axis.major_gridlines = None;
        }
        if solid && axis.kind == AxisKind::Value {
            axis.major = Some(1.0);
        }
    }
    chart
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_picture_of_its_own() {
        let palette = Palette::default();
        let mut seen: Vec<(ChartKind, Vec<u8>)> = Vec::new();
        for kind in ChartKind::ALL {
            let tile = chart_tile(*kind, &palette, (44.0, 32.0), 2.0).expect("a picture");
            assert_eq!(tile.size(0).width.0, 88);
            let dots = tile.as_bytes(0).expect("its dots").to_vec();
            assert!(dots.iter().any(|dot| *dot != 0), "{kind:?} is empty");
            for (other, theirs) in &seen {
                assert_ne!(*theirs, dots, "{other:?} and {kind:?} look alike");
            }
            seen.push((*kind, dots));
        }
    }
}
