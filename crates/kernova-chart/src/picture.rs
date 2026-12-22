//! A chart laid out: every mark on it, which part of the chart it is, and
//! drawing them.

use kernova_drawing::canvas::{Canvas, Font, TextSize};
use kernova_drawing::geometry::{Drawn, Shade, ShapePath};
use kernova_drawing::style::{Effects, Fill, Outline, ShapeStyle};
use kernova_drawing::{Affine, Color, Path, Rect, Scene, draw_shape};

/// A part of a chart, as one clicks on it. Series, groups and axes are by
/// their index in the chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Area,
    PlotArea,
    Title,
    Legend,
    LegendEntry(usize),
    Axis(usize),
    AxisTitle(usize),
    DisplayUnits(usize),
    MajorGridlines(usize),
    MinorGridlines(usize),
    Series(SeriesAt),
    Point(SeriesAt, usize),
    Labels(SeriesAt),
    Label(SeriesAt, usize),
    LeaderLines(SeriesAt),
    Trendline(SeriesAt, usize),
    TrendlineLabel(SeriesAt, usize),
    ErrorBars(SeriesAt, usize),
    DropLines(usize),
    HighLowLines(usize),
    UpBars(usize),
    DownBars(usize),
    SeriesLines(usize),
    DataTable,
    Walls,
}

/// Which series: its group, and its place in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SeriesAt {
    pub group: usize,
    pub series: usize,
}

/// Something drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub part: Part,
    pub ink: Ink,
    /// What it is cut off by: the plot area, for series that go past their
    /// axis.
    pub clip: Option<Rect>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ink {
    Shape {
        path: Path,
        fill: Fill,
        line: Option<Outline>,
        effects: Option<Box<Effects>>,
        /// What a gradient or a picture fills: the path's own box when
        /// `None`.
        whole: Option<Rect>,
        /// How much lighter (above zero) or darker a side of a body is.
        shade: f32,
    },
    /// One line of text, its baseline starting at the origin of `place`.
    Text {
        text: String,
        font: Font,
        color: Color,
        place: Affine,
        size: TextSize,
    },
}

/// Effects as a mark keeps them: most have none.
pub(crate) fn kept(effects: Effects) -> Option<Box<Effects>> {
    (!effects.is_none()).then(|| Box::new(effects))
}

/// A chart laid out at a size, in points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub width: f32,
    pub height: f32,
    /// In the order they are drawn.
    pub marks: Vec<Mark>,
    /// The plot area inside the axes.
    pub plot: Rect,
}

impl Picture {
    /// Draws the chart with its top left corner at the canvas's origin.
    pub fn draw(&self, canvas: &mut dyn Canvas, scene: &Scene) {
        let mut clip: Option<Rect> = None;
        for mark in &self.marks {
            if mark.clip != clip {
                if clip.is_some() {
                    canvas.pop();
                }
                if let Some(rect) = mark.clip {
                    canvas.push_clip(&Path::rect(rect));
                }
                clip = mark.clip;
            }
            mark.draw(canvas, scene);
        }
        if clip.is_some() {
            canvas.pop();
        }
    }

    /// The part drawn last at a place, no further than `reach` from it.
    pub fn part_at(&self, x: f32, y: f32, reach: f32) -> Option<Part> {
        self.marks
            .iter()
            .rev()
            .find(|mark| mark.is_at(x, y, reach))
            .map(|mark| mark.part)
    }

    /// The box around all marks of a part.
    pub fn bounds_of(&self, part: Part) -> Option<Rect> {
        self.marks
            .iter()
            .filter(|mark| mark.part == part)
            .filter_map(Mark::bounds)
            .reduce(Rect::union)
    }
}

impl Mark {
    /// The box around it, without the width of its line.
    pub fn bounds(&self) -> Option<Rect> {
        match &self.ink {
            Ink::Shape { path, .. } => path.bounds(),
            Ink::Text { place, size, .. } => Some(text_box(size).transformed(*place)),
        }
    }

    fn draw(&self, canvas: &mut dyn Canvas, scene: &Scene) {
        match &self.ink {
            Ink::Shape {
                path,
                fill,
                line,
                effects,
                whole,
                shade,
            } => {
                let Some(whole) = whole.or_else(|| path.bounds()) else {
                    return;
                };
                let filled = !matches!(fill, Fill::None);
                let drawn = Drawn {
                    paths: vec![ShapePath {
                        path: path.transformed(Affine::translate(-whole.x, -whole.y)),
                        shade: if !filled {
                            Shade::None
                        } else if *shade >= 0.3 {
                            Shade::Lighten
                        } else if *shade > 0.0 {
                            Shade::LightenLess
                        } else if *shade <= -0.3 {
                            Shade::Darken
                        } else if *shade < 0.0 {
                            Shade::DarkenLess
                        } else {
                            Shade::Normal
                        },
                        outlined: true,
                    }],
                    ..Drawn::default()
                };
                let style = ShapeStyle {
                    fill: fill.clone(),
                    outline: line.clone(),
                    effects: effects.as_deref().cloned().unwrap_or_default(),
                };
                draw_shape(
                    canvas,
                    &drawn,
                    (whole.width, whole.height),
                    Affine::translate(whole.x, whole.y),
                    &style,
                    scene,
                );
            }
            Ink::Text {
                text,
                font,
                color,
                place,
                ..
            } => {
                canvas.push_transform(*place);
                canvas.text(text, font, color.resolve(scene.palette), 0.0, 0.0);
                canvas.pop();
            }
        }
    }

    fn is_at(&self, x: f32, y: f32, reach: f32) -> bool {
        if self
            .clip
            .is_some_and(|clip| !clip.grow(reach).contains(x, y))
        {
            return false;
        }
        match &self.ink {
            Ink::Shape {
                path, fill, line, ..
            } => {
                let width = line.as_ref().map_or(0.0, |line| match line.ink {
                    Fill::None => 0.0,
                    _ => kernova_drawing::line::width(line),
                });
                let near = reach.max(width / 2.0);
                match path.bounds() {
                    Some(bounds) if bounds.grow(near).contains(x, y) => {}
                    _ => return false,
                }
                (!matches!(fill, Fill::None) && path.contains(x, y))
                    || (width > 0.0 && is_near(path, x, y, near))
            }
            Ink::Text { place, size, .. } => place.inverse().is_some_and(|back| {
                let (x, y) = back.apply(x, y);
                text_box(size).contains(x, y)
            }),
        }
    }
}

fn text_box(size: &TextSize) -> Rect {
    Rect::new(0.0, -size.ascent, size.width, size.height())
}

/// Whether a path runs within `reach` of a place.
fn is_near(path: &Path, x: f32, y: f32, reach: f32) -> bool {
    path.flatten(0.25).iter().any(|(points, closed)| {
        let last = closed.then(|| (points[points.len() - 1], points[0]));
        points
            .windows(2)
            .map(|pair| (pair[0], pair[1]))
            .chain(last)
            .any(|((ax, ay), (bx, by))| {
                let (dx, dy) = (bx - ax, by - ay);
                let length = dx * dx + dy * dy;
                let t = if length > 0.0 {
                    (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (ax + t * dx - x).hypot(ay + t * dy - y) <= reach
            })
    })
}
