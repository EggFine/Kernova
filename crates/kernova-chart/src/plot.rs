//! Drawing the series.

mod bars;
mod extras;
mod lines;
mod modern;
mod pies;
mod radar;
mod trees;

use crate::axes::{Plane, Ruler, Rulers};
use crate::dense;
use crate::labels::{self, Anchor, Spot};
use crate::layout::Layout;
use crate::look;
use crate::model::{Group, Kind};
use crate::picture::{Ink, Mark, Part, SeriesAt, kept};
use kernova_drawing::style::{Effects, Fill, Outline};
use kernova_drawing::{Path, Rect};

pub(crate) use extras::trend_line;
pub(crate) use lines::symbol;
pub(crate) use modern::{Step, step_look};
pub(crate) use pies::second as second_pie;
pub(crate) use trees::branches;

/// What is drawn under the axes' lines, and what over them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layer {
    Under,
    Over,
}

/// A group being drawn: its marks, and where labels can go.
pub(crate) struct Drawing<'a> {
    pub index: usize,
    pub group: &'a Group,
    pub marks: Vec<Mark>,
    pub spots: Vec<Spot>,
    /// What cuts marks off.
    pub clip: Option<Rect>,
}

impl<'a> Drawing<'a> {
    pub fn new(index: usize, group: &'a Group, clip: Option<Rect>) -> Self {
        Drawing {
            index,
            group,
            marks: Vec::new(),
            spots: Vec::new(),
            clip,
        }
    }

    pub fn at(&self, series: usize) -> SeriesAt {
        SeriesAt {
            group: self.index,
            series,
        }
    }

    pub fn shape(
        &mut self,
        part: Part,
        path: Path,
        fill: Fill,
        line: Option<Outline>,
        effects: Effects,
    ) {
        self.boxed(part, path, None, fill, line, effects);
    }

    /// A shape whose gradient fills `whole` rather than its own box.
    pub fn boxed(
        &mut self,
        part: Part,
        path: Path,
        whole: Option<Rect>,
        fill: Fill,
        line: Option<Outline>,
        effects: Effects,
    ) {
        if path.is_empty() || (matches!(fill, Fill::None) && line.is_none()) {
            return;
        }
        // Cut off only where it goes past the axes, or half the width of a
        // line along the edge would be lost.
        let clip = self.clip.filter(|clip| {
            let clip = clip.grow(0.5);
            path.bounds().is_some_and(|at| {
                at.x < clip.x
                    || at.y < clip.y
                    || at.right() > clip.right()
                    || at.bottom() > clip.bottom()
            })
        });
        self.marks.push(Mark {
            part,
            ink: Ink::Shape {
                path,
                fill,
                line,
                effects: kept(effects),
                whole,
                shade: 0.0,
            },
            clip,
        });
    }

    /// A marker about a place: whole, or not at all when that is off the
    /// plot.
    pub fn marker(&mut self, part: Part, (x, y): (f32, f32), mark: look::Mark) {
        if self.clip.is_none_or(|clip| clip.grow(0.5).contains(x, y)) {
            let clip = self.clip.take();
            let path = symbol(mark.symbol, x, y, mark.size / 2.0);
            self.shape(part, path, mark.fill, mark.line, mark.effects);
            self.clip = clip;
        }
    }

    /// A place for a label that says `value` rather than the point's own.
    pub fn stands(&mut self, series: usize, point: usize, anchor: Anchor, value: Option<f64>) {
        self.spots.push(Spot {
            at: self.at(series),
            point,
            anchor,
            value,
        });
    }

    pub fn anchor(&mut self, series: usize, point: usize, anchor: Anchor) {
        self.stands(series, point, anchor, None);
    }
}

/// Which kinds are drawn first: areas behind bars behind lines, as Excel
/// layers them.
fn rank(kind: &Kind) -> u8 {
    match kind {
        Kind::Area(_) => 0,
        Kind::Line(_) => 2,
        Kind::Scatter => 3,
        Kind::Bubble(_) => 4,
        _ => 1,
    }
}

/// Draws the groups that have axes, one layer of them.
pub(crate) fn draw_on_axes(
    layout: &mut Layout,
    rulers: &Rulers,
    made: &[Option<Ruler>],
    plot: Rect,
    layer: Layer,
) {
    let chart = layout.chart;
    let mut order: Vec<(usize, &Group)> = chart.groups.iter().enumerate().collect();
    order.sort_by_key(|(_, group)| (rulers.is_secondary(group), rank(&group.kind)));
    let mut anchored = Vec::new();
    for (index, group) in order {
        let own = if rank(&group.kind) < 2 {
            Layer::Under
        } else {
            Layer::Over
        };
        let Some(plane) = rulers.plane(made, group, plot) else {
            continue;
        };
        if own != layer {
            continue;
        }
        let mut drawing = Drawing::new(index, group, Some(plot));
        match &group.kind {
            Kind::Bar(bars) => bars::draw(layout, &mut drawing, bars, &plane),
            Kind::Line(lines) => lines::draw_lines(layout, &mut drawing, lines, &plane),
            Kind::Area(areas) => lines::draw_areas(layout, &mut drawing, areas, &plane),
            Kind::Scatter => lines::draw_scatter(layout, &mut drawing, &plane),
            Kind::Bubble(bubbles) => bars::draw_bubbles(layout, &mut drawing, bubbles, &plane),
            Kind::Histogram(_) => modern::draw_histogram(layout, &mut drawing, &plane, None),
            Kind::Pareto(_) => {
                let line = rulers.second_plane(made, group, plot);
                modern::draw_histogram(layout, &mut drawing, &plane, line.as_ref());
            }
            Kind::Waterfall { connectors } => {
                modern::draw_waterfall(layout, &mut drawing, *connectors, &plane);
            }
            Kind::Boxes(boxes) => modern::draw_boxes(layout, &mut drawing, boxes, &plane),
            Kind::Funnel { gap } => modern::draw_funnel(layout, &mut drawing, *gap, &plane),
            _ => continue,
        }
        extras::draw(layout, &mut drawing, &plane);
        dense::thin(&mut drawing.marks);
        layout.taken.add(&drawing.marks);
        layout.marks.append(&mut drawing.marks);
        anchored.push((group, drawing.spots));
    }
    // Labels come after all series of their layer, so that no bar of a
    // later one hides them.
    for (group, mut spots) in anchored {
        labels::draw(layout, group, &spots, plot);
        layout.spots.append(&mut spots);
    }
}

/// Draws the groups without axes.
pub(crate) fn draw(layout: &mut Layout, _: &Rulers, plot: Rect) {
    let chart = layout.chart;
    for (index, group) in chart.groups.iter().enumerate() {
        let mut drawing = Drawing::new(index, group, None);
        match &group.kind {
            Kind::Pie(pie) => pies::draw(layout, &mut drawing, pie, plot),
            Kind::PieOfPie(pie) => pies::draw_two(layout, &mut drawing, pie, plot),
            Kind::Treemap { parents } => {
                trees::draw_treemap(layout, &mut drawing, *parents, plot);
            }
            Kind::Sunburst => trees::draw_sunburst(layout, &mut drawing, plot),
            Kind::Radar { filled } => radar::draw(layout, &mut drawing, *filled, plot),
            _ => continue,
        }
        dense::thin(&mut drawing.marks);
        layout.taken.add(&drawing.marks);
        layout.marks.append(&mut drawing.marks);
        labels::draw(layout, group, &drawing.spots, plot);
        layout.spots.append(&mut drawing.spots);
    }
}

impl Plane<'_> {
    /// The rectangle between two places along the axes, as shares.
    pub fn rect(&self, along: (f64, f64), up: (f64, f64)) -> Rect {
        let (ax, ay) = self.at(along.0, up.0);
        let (bx, by) = self.at(along.1, up.1);
        Rect::new(ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs())
    }
}
