//! Charts in three dimensions: the bodies that stand in the box, and the
//! walls and axes around it.

mod surface;

use crate::axes::{self, Fitted, Frame, Plane, Ruler, Rulers};
use crate::data;
use crate::labels::{self, Anchor, Spot};
use crate::layout::{Layout, push_shape};
use crate::look;
use crate::model::{Areas, Bars, Body, Chart, Group, Grouping, Kind, Lines, Look};
use crate::picture::{Ink, Mark, Part, SeriesAt, kept};
use crate::scale::Bands;
use crate::space::{Proportions, Space, Vec3, dot, hull, less, middle, normal};
use kernova_drawing::style::{Effects, Fill, Gradient, GradientShape, Outline, Stop};
use kernova_drawing::{Color, Path, Rect};

pub(crate) use surface::{band_keys, settle};

/// Whether a kind of chart stands in a box.
pub(crate) fn is_deep(kind: &Kind) -> bool {
    match kind {
        Kind::Bar(bars) => bars.body.is_some(),
        Kind::Line(lines) => lines.deep,
        Kind::Area(areas) => areas.deep,
        Kind::Surface(_) => true,
        _ => false,
    }
}

/// The group that says how a chart stands in its box, if it does.
pub(crate) fn leader(chart: &Chart) -> Option<&Group> {
    chart.groups.iter().find(|group| is_deep(&group.kind))
}

/// How many series there are one behind another.
fn rows(group: &Group) -> usize {
    let alone = match &group.kind {
        Kind::Bar(bars) => !bars.deep,
        Kind::Area(areas) => areas.grouping != Grouping::Standard,
        Kind::Line(lines) => lines.grouping != Grouping::Standard,
        _ => false,
    };
    if alone { 1 } else { group.series.len().max(1) }
}

/// The room behind and before a body, as a share of it.
fn gap_depth(kind: &Kind) -> f64 {
    let gap = match kind {
        Kind::Bar(bars) => bars.gap_depth,
        Kind::Line(lines) => lines.gap_depth,
        Kind::Area(areas) => areas.gap_depth,
        _ => 0.0,
    };
    f64::from(gap.clamp(0.0, 5.0))
}

/// How deep the box is against how long its axis of categories is.
fn proportions(chart: &Chart, group: &Group) -> Proportions {
    let count = data::count(group).max(1) as f64;
    let deep = rows(group) as f64;
    // Columns are as deep as they are wide; what runs along the axis is as
    // deep as one category is long.
    let (own, sideways) = match &group.kind {
        Kind::Bar(bars) => {
            let step = 1.0 - f64::from(bars.overlap.clamp(-1.0, 1.0));
            let beside = if bars.deep {
                1.0
            } else {
                1.0 + step * (group.series.len().max(1) - 1) as f64
            };
            let long = count * (beside + f64::from(bars.gap.max(0.0)));
            (deep * (1.0 + gap_depth(&group.kind)) / long, bars.sideways)
        }
        Kind::Surface(_) => (((deep - 1.0) / (count - 1.0).max(1.0)).max(0.35), false),
        _ if deep > 1.0 => ((deep / count.max(2.0)).max(0.3), false),
        _ => (1.0 / count.max(2.0), false),
    };
    let view = chart.view.unwrap_or_default();
    Proportions {
        depth: own.clamp(0.06, 2.5) * f64::from(view.depth.clamp(0.2, 20.0)),
        sideways,
    }
}

/// The box with its axes around it.
struct Stage {
    space: Space,
    /// Which of the axes goes into the page.
    into: Option<usize>,
    sideways: bool,
    is_sheet: bool,
}

impl Stage {
    /// The place that is this far along the axis of categories, up the axis
    /// of values and into the box, all as shares.
    fn place(&self, along: f64, up: f64, into: f64) -> Vec3 {
        let [w, h, d] = self.space.size;
        if self.sideways {
            [up * w, along * h, into * d]
        } else {
            [along * w, up * h, into * d]
        }
    }

    /// The axis of the box that is up the values.
    fn up(&self) -> usize {
        usize::from(!self.sideways)
    }

    fn share(&self, axis: usize, at: f64) -> f64 {
        at / self.space.size[axis].max(1e-9)
    }
}

impl Frame for Stage {
    fn front(&self) -> Rect {
        let front = self.space.front();
        if self.space.is_square() {
            return front;
        }
        // Gridlines that run off at a slant can be nearer to each other.
        let more = front.height * 0.3;
        Rect::new(
            front.x,
            front.y - more / 2.0,
            front.width,
            front.height + more,
        )
    }

    fn reach(&self) -> Rect {
        self.space.bounds()
    }

    fn at(&self, ruler: &Ruler, cross: f64, share: f64) -> (f32, f32) {
        let space = &self.space;
        let [w, h, _] = space.size;
        let near = space.lowest(2);
        if Some(ruler.axis) == self.into {
            let x = space.lowest(0);
            return space.page([x, 0.0, share * space.size[2]]);
        }
        if ruler.across {
            return space.page([share * w, cross * h, near]);
        }
        // At the outermost of the upright edges, and otherwise in front.
        let (x, z) = if cross < 1e-6 || cross > 1.0 - 1e-6 {
            let edges = [
                (0.0, 0.0),
                (w, 0.0),
                (0.0, space.size[2]),
                (w, space.size[2]),
            ];
            let out = if cross < 0.5 { 1.0 } else { -1.0 };
            let left = |(x, z): &(f64, f64)| space.page([*x, 0.0, *z]).0 * out;
            let far = edges.iter().min_by(|a, b| left(a).total_cmp(&left(b)));
            far.copied().unwrap_or((0.0, 0.0))
        } else {
            (cross * w, near)
        };
        space.page([x, share * h, z])
    }

    fn gap(&self, ruler: &Ruler) -> f32 {
        // Names under a corner keep clear of those beside it.
        if ruler.across { 3.0 } else { 0.0 }
    }

    fn cross(&self, ruler: &Ruler, cross: f64) -> f64 {
        // A sheet lies over the foot of the box, wherever nought is.
        if self.is_sheet && ruler.across {
            0.0
        } else {
            cross
        }
    }

    fn drop(&self, ruler: &Ruler) -> f32 {
        // At the left it starts where the values do: below their lowest.
        let beside = self.is_far(ruler, true) || self.space.is_level();
        if Some(ruler.axis) == self.into && !beside {
            0.5
        } else {
            0.0
        }
    }

    fn lean(&self, ruler: &Ruler) -> f32 {
        if !ruler.across || self.space.is_square() {
            return 0.0;
        }
        let (from, to) = (self.at(ruler, 0.0, 0.0), self.at(ruler, 0.0, 1.0));
        let slope = (to.1 - from.1) / (to.0 - from.0).abs().max(1.0);
        let slope = slope * (to.0 - from.0).signum();
        -slope.signum() * ((slope.abs() - 0.15) / 0.35).clamp(0.0, 1.0)
    }

    fn is_far(&self, ruler: &Ruler, far: bool) -> bool {
        if Some(ruler.axis) != self.into {
            return far;
        }
        let (at, _) = self.at(ruler, 0.0, 0.5);
        at > self.space.bounds().center().0
    }

    fn is_hidden(&self, ruler: &Ruler) -> bool {
        let (from, to) = (self.at(ruler, 0.0, 0.0), self.at(ruler, 0.0, 1.0));
        (from.0 - to.0).hypot(from.1 - to.1) < 8.0
    }
}

/// How a body is filled and lined.
struct Skin {
    part: Part,
    fill: Fill,
    line: Option<Outline>,
    effects: Effects,
}

impl Skin {
    /// Whether nothing behind shows through.
    fn is_solid(&self) -> bool {
        match &self.fill {
            Fill::Solid(color) => color.alpha >= 1.0,
            Fill::Gradient(gradient) => gradient.stops.iter().all(|stop| stop.color.alpha >= 1.0),
            _ => false,
        }
    }

    fn mark(&self, corners: &[(f32, f32)], shade: f32, marks: &mut Vec<Mark>) {
        self.push(
            Path::polygon(corners),
            self.fill.clone(),
            self.line.clone(),
            shade,
            marks,
        );
    }

    fn push(
        &self,
        path: Path,
        fill: Fill,
        line: Option<Outline>,
        shade: f32,
        marks: &mut Vec<Mark>,
    ) {
        if matches!(fill, Fill::None) && line.is_none() {
            return;
        }
        marks.push(Mark {
            part: self.part,
            ink: Ink::Shape {
                path,
                fill,
                line,
                effects: None,
                whole: None,
                shade,
            },
            clip: None,
        });
    }

    /// The whole body in one piece, under its sides: it closes the seams
    /// between them, and casts the shadow.
    fn under(&self, around: &[(f32, f32)], shade: f32, marks: &mut Vec<Mark>) {
        if !self.is_solid() {
            return;
        }
        let from = marks.len();
        self.push(Path::polygon(around), self.fill.clone(), None, shade, marks);
        if let Some(Mark {
            ink: Ink::Shape { effects, .. },
            ..
        }) = marks.get_mut(from)
        {
            *effects = kept(self.effects.clone());
        }
    }
}

/// A colour lighter by a share, or darker below zero.
pub(crate) fn lit(color: Color, more: f32) -> Color {
    if more >= 0.0 {
        let kept = 1.0 - more;
        color.lum(color.lum_mod * kept, color.lum_off * kept + more)
    } else {
        let kept = 1.0 + more;
        color.lum(color.lum_mod * kept, color.lum_off * kept)
    }
}

/// Something in the box, with how far it is along each of the axes.
struct Piece {
    away: Vec3,
    marks: Vec<Mark>,
}

/// What stands in the box: on one side of the plane the values start from,
/// and on the other.
#[derive(Default)]
struct Pieces {
    below: Vec<Piece>,
    above: Vec<Piece>,
}

impl Pieces {
    fn add(&mut self, space: &Space, below: bool, low: Vec3, high: Vec3, marks: Vec<Mark>) {
        let side = if below {
            &mut self.below
        } else {
            &mut self.above
        };
        side.push(Piece {
            away: space.distance(low, high),
            marks,
        });
    }
}

/// The furthest first: by rows, then along, then up.
fn sorted(mut pieces: Vec<Piece>) -> impl Iterator<Item = Mark> {
    pieces.sort_by(|a, b| {
        let by = |axis: usize| b.away[axis].total_cmp(&a.away[axis]);
        by(2).then(by(0)).then(by(1))
    });
    pieces.into_iter().flat_map(|piece| piece.marks)
}

/// The corners of the box around some places.
fn ends(places: &[Vec3]) -> (Vec3, Vec3) {
    let mut low = [f64::MAX; 3];
    let mut high = [f64::MIN; 3];
    for place in places {
        for axis in 0..3 {
            low[axis] = low[axis].min(place[axis]);
            high[axis] = high[axis].max(place[axis]);
        }
    }
    (low, high)
}

/// Draws a body between two rings of as many corners, flat side by flat
/// side.
fn block(space: &Space, skin: &Skin, lower: &[Vec3], upper: &[Vec3], marks: &mut Vec<Mark>) {
    let all: Vec<Vec3> = lower.iter().chain(upper).copied().collect();
    let inside = middle(&all);
    let page: Vec<(f32, f32)> = all.iter().map(|corner| space.page(*corner)).collect();
    skin.under(&hull(&page), 0.0, marks);
    let count = lower.len();
    let mut sides: Vec<Vec<Vec3>> = (0..count)
        .map(|i| {
            let next = (i + 1) % count;
            vec![lower[i], lower[next], upper[next], upper[i]]
        })
        .collect();
    sides.push(lower.to_vec());
    sides.push(upper.to_vec());
    for side in sides {
        let mut outward = normal(&side);
        let at = middle(&side);
        if dot(outward, less(at, inside)) < 0.0 {
            outward = outward.map(|part| -part);
        }
        if dot(outward, outward) > 0.5 && space.is_seen(at, outward) {
            let corners: Vec<(f32, f32)> = side.iter().map(|corner| space.page(*corner)).collect();
            skin.mark(&corners, space.shade(outward), marks);
        }
    }
}

/// Draws a round body between two rings, shaded around. `up` is the axis
/// of the box it goes along.
fn round(
    space: &Space,
    skin: &Skin,
    lower: &[Vec3],
    upper: &[Vec3],
    up: usize,
    marks: &mut Vec<Mark>,
) {
    let on_page = |ring: &[Vec3]| -> Vec<(f32, f32)> {
        ring.iter().map(|corner| space.page(*corner)).collect()
    };
    let (low, high) = (on_page(lower), on_page(upper));
    let all: Vec<(f32, f32)> = low.iter().chain(&high).copied().collect();
    let around = hull(&all);
    skin.under(&around, 0.0, marks);
    // Its shade from one edge to the other: across the page for one that
    // stands, down it for one that lies.
    let (left, toward) = space.across();
    let from = if up == 1 { left } else { [0.0, 1.0, 0.0] };
    let fill = match &skin.fill {
        Fill::Solid(color) => {
            const STEPS: usize = 10;
            let stops = (0..=STEPS).map(|step| {
                let at = step as f64 / STEPS as f64;
                let angle = (1.0 - 2.0 * at).acos();
                let outward = std::array::from_fn(|axis| {
                    from[axis] * angle.cos() + toward[axis] * angle.sin()
                });
                Stop {
                    at: at as f32,
                    color: lit(*color, space.shade(outward)),
                }
            });
            Fill::Gradient(Gradient {
                stops: stops.collect(),
                shape: GradientShape::Linear {
                    angle: if up == 1 { 0.0 } else { 90.0 },
                    scaled: false,
                },
                turns: false,
            })
        }
        fill => fill.clone(),
    };
    skin.push(Path::polygon(&around), fill, skin.line.clone(), 0.0, marks);
    let inside = middle(&[middle(lower), middle(upper)]);
    for (ring, page) in [(lower, low), (upper, high)] {
        let at = middle(ring);
        let mut outward = normal(ring);
        if dot(outward, less(at, inside)) < 0.0 {
            outward = outward.map(|part| -part);
        }
        if dot(outward, outward) > 0.5 && space.is_seen(at, outward) {
            skin.mark(&page, space.shade(outward), marks);
        }
    }
}

/// Everything a group in the box is drawn by.
struct Scene<'a> {
    layout: &'a Layout<'a>,
    stage: &'a Stage,
    plane: Plane<'a>,
    into: Bands,
    index: usize,
    group: &'a Group,
    pieces: Pieces,
    spots: Vec<Spot>,
}

impl Scene<'_> {
    fn at(&self, series: usize) -> SeriesAt {
        SeriesAt {
            group: self.index,
            series,
        }
    }

    /// A body's skin: a series', or one of its points'.
    fn skin(&self, s: usize, point: Option<usize>, below: bool) -> Skin {
        let series = &self.group.series[s];
        let (fill, line, effects) = look::body(self.layout.chart, self.group, series, point, below);
        let part = match point {
            Some(point) => Part::Point(self.at(s), point),
            None => Part::Series(self.at(s)),
        };
        Skin {
            part,
            fill,
            line,
            effects,
        }
    }

    /// Where a row of bodies starts and ends into the box, as shares.
    fn row(&self, row: usize) -> (f64, f64) {
        let half = self.into.width() / (1.0 + gap_depth(&self.group.kind)) / 2.0;
        let middle = self.into.center(row as f64);
        (middle - half, middle + half)
    }

    fn spot(&mut self, series: usize, point: usize, anchor: Anchor) {
        self.spots.push(Spot {
            at: self.at(series),
            point,
            anchor,
            value: None,
        });
    }
}

/// Lays the box out in `room` with its axes around it, and draws what is in
/// it. Returns the box around the plot.
pub(crate) fn draw(layout: &mut Layout, rulers: Rulers, group: &Group, room: Rect) -> Rect {
    let chart = layout.chart;
    let view = chart.view.unwrap_or_default();
    let proportions = proportions(chart, group);
    let into = group.axes.get(2).and_then(|id| rulers.index_of(*id));
    let Fitted {
        frame: stage,
        made,
        mut marks,
    } = axes::fit(layout, &rulers, room, |room| Stage {
        space: Space::new(&view, proportions, room),
        into,
        sideways: proportions.sideways,
        is_sheet: matches!(group.kind, Kind::Surface(_)),
    });
    let plot = stage.space.bounds();
    layout.taken.add(&marks);
    layout.plot_background(plot);

    let mut pieces = Pieces::default();
    let mut anchored = Vec::new();
    let mut floor = 0.0;
    let mut flat = Vec::new();
    for (index, group) in chart.groups.iter().enumerate() {
        let Some(plane) = rulers.plane(&made, group, stage.space.front()) else {
            continue;
        };
        if !is_deep(&group.kind) {
            continue;
        }
        floor = rulers.floor_of(&made, group);
        let ruler = group.axes.get(2).and_then(|id| {
            let ruler = made.get(rulers.index_of(*id)?)?.as_ref()?;
            ruler.bands().cloned()
        });
        let between = !matches!(group.kind, Kind::Surface(_));
        let mut scene = Scene {
            layout,
            stage: &stage,
            plane,
            into: ruler
                .filter(|_| rows(group) > 1 || !between)
                .unwrap_or_else(|| Bands::new(rows(group), between, false)),
            index,
            group,
            pieces: Pieces::default(),
            spots: Vec::new(),
        };
        match &group.kind {
            Kind::Bar(bars) => scene.bars(bars),
            Kind::Line(lines) => scene.ribbons(lines),
            Kind::Area(areas) => scene.areas(areas),
            Kind::Surface(surface) => scene.surface(surface, &mut flat),
            _ => {}
        }
        pieces.below.append(&mut scene.pieces.below);
        pieces.above.append(&mut scene.pieces.above);
        anchored.push((group, scene.spots));
    }

    let mut base = Vec::new();
    walls(layout, &stage, &rulers, &made, &mut base);
    layout.marks.append(&mut base);
    let titles = axes::split_titles(&mut marks);
    let mut ground = flat;
    ground_of(layout, &stage, &rulers, &made, floor, &mut ground);
    ground.append(&mut marks);
    // The plane the bodies stand on parts what is on either side of it.
    let space = &stage.space;
    let above = space.is_far(stage.up(), 0.0);
    let (first, last) = if above {
        (pieces.below, pieces.above)
    } else {
        (pieces.above, pieces.below)
    };
    layout.marks.extend(sorted(first));
    layout.marks.append(&mut ground);
    layout.marks.extend(sorted(last));
    for (group, spots) in anchored {
        labels::draw(layout, group, &spots, plot);
    }
    layout.marks.extend(titles);
    plot
}

/// The walls behind everything, with the gridlines on them.
fn walls(
    layout: &Layout,
    stage: &Stage,
    rulers: &Rulers,
    made: &[Option<Ruler>],
    marks: &mut Vec<Mark>,
) {
    let space = &stage.space;
    let [w, h, d] = space.size;
    let back = space.sides(2).0;
    let looks = &layout.chart.walls;
    let side = if stage.sideways { 1 } else { 0 };
    let far = space.sides(side).0;
    let sides = if stage.sideways {
        [[0.0, far, 0.0], [w, far, 0.0], [w, far, d], [0.0, far, d]]
    } else {
        [[far, 0.0, 0.0], [far, h, 0.0], [far, h, d], [far, 0.0, d]]
    };
    let backs = [
        [0.0, 0.0, back],
        [w, 0.0, back],
        [w, h, back],
        [0.0, h, back],
    ];
    panel(space, &looks.side, &sides, marks);
    panel(space, &looks.back, &backs, marks);
    lines_on(stage, rulers, made, marks, |ruler, share, path| {
        let into = Some(ruler.axis) == stage.into;
        let up = !into && ruler.across == stage.sideways;
        let mut line = |from: Vec3, to: Vec3| {
            let (from, to) = (space.page(from), space.page(to));
            path.move_to(from.0, from.1).line_to(to.0, to.1);
        };
        let (back, side) = (stage.share(2, back), stage.share(side, far));
        if into {
            line(stage.place(side, 0.0, share), stage.place(side, 1.0, share));
        } else if up {
            line(stage.place(0.0, share, back), stage.place(1.0, share, back));
            line(stage.place(side, share, 0.0), stage.place(side, share, 1.0));
        } else {
            line(stage.place(share, 0.0, back), stage.place(share, 1.0, back));
        }
    });
}

/// The plane the bodies stand on, with its gridlines.
fn ground_of(
    layout: &Layout,
    stage: &Stage,
    rulers: &Rulers,
    made: &[Option<Ruler>],
    floor: f64,
    marks: &mut Vec<Mark>,
) {
    let space = &stage.space;
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .map(|(along, into)| stage.place(along, floor, into));
    let mut own = Vec::new();
    panel(space, &layout.chart.walls.floor, &corners, &mut own);
    lines_on(stage, rulers, made, &mut own, |ruler, share, path| {
        let into = Some(ruler.axis) == stage.into;
        if !into && ruler.across == stage.sideways {
            return;
        }
        let (from, to) = if into {
            (
                stage.place(0.0, floor, share),
                stage.place(1.0, floor, share),
            )
        } else {
            (
                stage.place(share, floor, 0.0),
                stage.place(share, floor, 1.0),
            )
        };
        let (from, to) = (space.page(from), space.page(to));
        path.move_to(from.0, from.1).line_to(to.0, to.1);
    });
    // What is on the ground already lies on it.
    own.append(marks);
    *marks = own;
}

fn panel(space: &Space, look: &Look, corners: &[Vec3], marks: &mut Vec<Mark>) {
    let page: Vec<(f32, f32)> = corners.iter().map(|corner| space.page(*corner)).collect();
    push_shape(
        marks,
        Part::Walls,
        Path::polygon(&page),
        look.fill.clone().unwrap_or_default(),
        look.line.clone().and_then(look::visible),
        look.effects.clone(),
    );
}

/// The gridlines of all axes, as `add` draws them at a share of an axis.
fn lines_on(
    stage: &Stage,
    rulers: &Rulers,
    made: &[Option<Ruler>],
    marks: &mut Vec<Mark>,
    add: impl Fn(&Ruler, f64, &mut Path),
) {
    for minor in [true, false] {
        for ruler in made.iter().flatten() {
            let axis = &rulers.axes[ruler.axis];
            let look = if minor {
                &axis.minor_gridlines
            } else {
                &axis.major_gridlines
            };
            let Some(look) = look else { continue };
            // Seen from above, the values' own lines are only its edge.
            if stage.is_hidden(ruler) {
                continue;
            }
            let mut path = Path::new();
            for share in axes::tick_shares(axis, ruler, minor) {
                add(ruler, share, &mut path);
            }
            let (part, share) = if minor {
                (Part::MinorGridlines(ruler.axis), 0.05)
            } else {
                (Part::MajorGridlines(ruler.axis), 0.15)
            };
            let line = look::rule(look, share);
            let effects = look.effects.clone();
            push_shape(marks, part, path, Fill::None, line, effects);
        }
    }
}

impl Scene<'_> {
    fn bars(&mut self, bars: &Bars) {
        let group = self.group;
        let spans = data::spans(group, self.layout.chart.blanks);
        let Some(bands) = self.plane.along.bands().cloned() else {
            return;
        };
        let count = if bars.deep { 1 } else { group.series.len() };
        let step = 1.0 - f64::from(bars.overlap.clamp(-1.0, 1.0));
        let across = 1.0 + step * count.saturating_sub(1) as f64;
        let width = bands.width() / (across + f64::from(bars.gap.max(0.0)));
        let forward = if bands.reversed { -1.0 } else { 1.0 };
        let floor = self.plane.floor();
        let share = |plane: &Plane, value: f64| plane.up_of(value).unwrap_or(floor);
        let body = bars.body.unwrap_or_default();
        for i in 0..data::count(group) {
            let Some(middle) = bands.of_point(i) else {
                continue;
            };
            // How far each stack goes, for bodies that narrow to its end.
            let mut reach = (floor, floor);
            for (_, to) in spans.iter().filter_map(|spans| spans[i]) {
                let to = share(&self.plane, to);
                reach = (reach.0.min(to), reach.1.max(to));
            }
            for (s, spans) in spans.iter().enumerate() {
                let Some((from, to)) = spans[i] else { continue };
                let place = if bars.deep { 0.0 } else { step * s as f64 };
                let start = middle + forward * width * (place - across / 2.0);
                let along = (start, start + forward * width);
                let row = self.row(if bars.deep { s } else { 0 });
                let foot = if bars.grouping == Grouping::Standard {
                    floor
                } else {
                    share(&self.plane, from)
                };
                let end = share(&self.plane, to);
                let below = end < foot || (end == foot && end < floor);
                let apex = match body {
                    Body::ConeToMax | Body::PyramidToMax if below => 0.0,
                    Body::ConeToMax | Body::PyramidToMax => 1.0,
                    _ if bars.grouping == Grouping::Standard => end,
                    _ if below => reach.0,
                    _ => reach.1,
                };
                let narrow = |at: f64| {
                    if matches!(body, Body::Box | Body::Cylinder) || apex == floor {
                        1.0
                    } else {
                        ((apex - at) / (apex - floor)).clamp(0.0, 1.0)
                    }
                };
                // Cut off where the axis ends.
                let (foot, end) = (foot.clamp(0.0, 1.0), end.clamp(0.0, 1.0));
                let round_body = matches!(body, Body::Cylinder | Body::Cone | Body::ConeToMax);
                let corners = if round_body { 48 } else { 4 };
                let (ca, ha) = ((along.0 + along.1) / 2.0, (along.1 - along.0).abs() / 2.0);
                let (ci, hi) = ((row.0 + row.1) / 2.0, (row.1 - row.0) / 2.0);
                let stage = self.stage;
                let ring = |at: f64| -> Vec<Vec3> {
                    let size = narrow(at);
                    (0..corners)
                        .map(|corner| {
                            let (dx, dz) = if round_body {
                                let turn = corner as f64 / corners as f64;
                                (turn * std::f64::consts::TAU).sin_cos()
                            } else {
                                [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][corner]
                            };
                            stage.place(ca + dx * ha * size, at, ci + dz * hi * size)
                        })
                        .collect()
                };
                let (lower, upper) = (ring(foot.min(end)), ring(foot.max(end)));
                let skin = self.skin(s, Some(i), to < from);
                let mut marks = Vec::new();
                let space = &stage.space;
                if round_body {
                    round(space, &skin, &lower, &upper, stage.up(), &mut marks);
                } else {
                    block(space, &skin, &lower, &upper, &mut marks);
                }
                let whole = [
                    stage.place(along.0, foot, row.0),
                    stage.place(along.1, end, row.1),
                ];
                let (low, high) = ends(&whole);
                self.pieces.add(space, below, low, high, marks);

                // Labels go by its front, but past its end by its back, which
                // the sides of what is beside it do not hide.
                let near = self.stage.share(2, space.sides(2).1);
                let standard = bars.grouping == Grouping::Standard;
                let into = if (near < 0.5) == standard {
                    row.0.max(row.1)
                } else {
                    row.0.min(row.1)
                };
                let corners = [
                    (along.0, foot),
                    (along.1, foot),
                    (along.1, end),
                    (along.0, end),
                ]
                .map(|(along, up)| space.page(self.stage.place(along, up, into)));
                let Some(rect) = Path::polyline(&corners).bounds() else {
                    continue;
                };
                let has_more = !bars.deep && s + 1 < group.series.len();
                let rect = if self.stage.sideways && standard && has_more {
                    // Beside a bar that lies under another, half way between
                    // its front and its back: what is under it hides as much
                    // as what is over it.
                    let down = space.page(self.stage.place(0.0, 0.0, near)).1
                        - space.page(self.stage.place(0.0, 0.0, into)).1;
                    Rect::new(
                        rect.x,
                        rect.y + down.max(0.0) / 2.0,
                        rect.width,
                        rect.height,
                    )
                } else {
                    rect
                };
                let away = match (self.stage.sideways, below) {
                    (false, false) => (0.0, -1.0),
                    (false, true) => (0.0, 1.0),
                    (true, false) => (1.0, 0.0),
                    (true, true) => (-1.0, 0.0),
                };
                self.spot(
                    s,
                    i,
                    Anchor::Bar {
                        rect,
                        away,
                        past: 0.0,
                    },
                );
            }
        }
    }

    /// Where the points of each series are, as shares along and from and to
    /// where up: in the order they are along the axis.
    fn edges(&self, stacked: bool) -> Vec<Vec<(usize, f64, f64, f64)>> {
        let group = self.group;
        let floor = self.plane.floor();
        data::spans(group, self.layout.chart.blanks)
            .iter()
            .enumerate()
            .map(|(s, spans)| {
                let mut points: Vec<(usize, f64, f64, f64)> = spans
                    .iter()
                    .enumerate()
                    .filter_map(|(i, span)| {
                        let (from, to) = (*span)?;
                        let share = |value: f64| {
                            let share = self.plane.up_of(value).unwrap_or(floor);
                            share.clamp(0.0, 1.0)
                        };
                        let foot = if stacked { share(from) } else { floor };
                        let along = self.plane.along_of(group, s, i)?;
                        Some((i, along, foot, share(to)))
                    })
                    .collect();
                points.sort_by(|a, b| a.1.total_cmp(&b.1));
                points
            })
            .collect()
    }

    /// Lines from the points down to the ground, in the middle of a row.
    fn drop_lines(&mut self, look: &Option<Look>, edges: &[Vec<(usize, f64, f64, f64)>]) {
        let Some(look) = look else { return };
        let floor = self.plane.floor();
        let line = look::rule(look, 0.35);
        for (s, points) in edges.iter().enumerate() {
            let row = self.row(if rows(self.group) > 1 { s } else { 0 });
            let into = (row.0 + row.1) / 2.0;
            for (_, along, _, top) in points {
                let ends = [
                    self.stage.place(*along, floor, into),
                    self.stage.place(*along, *top, into),
                ];
                let page = ends.map(|end| self.stage.space.page(end));
                let mut marks = Vec::new();
                push_shape(
                    &mut marks,
                    Part::DropLines(self.index),
                    Path::polyline(&page),
                    Fill::None,
                    line.clone(),
                    look.effects.clone(),
                );
                let (low, high) = self::ends(&ends);
                let space = &self.stage.space;
                self.pieces.add(space, *top < floor, low, high, marks);
            }
        }
    }

    fn ribbons(&mut self, lines: &Lines) {
        let edges = self.edges(false);
        self.drop_lines(&lines.drop_lines, &edges);
        let chart = self.layout.chart;
        let stage = self.stage;
        let space = &stage.space;
        let many = rows(self.group) > 1;
        // How much a page's point is along the box.
        let bleed = 0.4 / f64::from(space.front().width);
        for (s, points) in edges.iter().enumerate() {
            let row = self.row(if many { s } else { 0 });
            let series = &self.group.series[s];
            for pair in points.windows(2) {
                let ((before, a0, _, v0), (i, a1, _, v1)) = (pair[0], pair[1]);
                if i > before + 1
                    && chart.blanks != crate::model::Blanks::Span
                    && (before + 1..i).any(|gap| series.values.get(gap).is_none())
                {
                    continue;
                }
                let skin = self.skin(s, Some(i), false);
                let skin = Skin {
                    part: Part::Series(self.at(s)),
                    ..skin
                };
                let mut marks = Vec::new();
                let corners = [
                    stage.place(a0, v0, row.0),
                    stage.place(a1, v1, row.0),
                    stage.place(a1, v1, row.1),
                    stage.place(a0, v0, row.1),
                ];
                let mut up = normal(&corners);
                if up[1] < 0.0 {
                    up = up.map(|part| -part);
                }
                // A little longer than it is, under the next one.
                let more = (v1 - v0) / (a1 - a0).max(1e-9) * bleed;
                let long = [
                    stage.place(a0 - bleed, v0 - more, row.0),
                    stage.place(a1 + bleed, v1 + more, row.0),
                    stage.place(a1 + bleed, v1 + more, row.1),
                    stage.place(a0 - bleed, v0 - more, row.1),
                ];
                let drawn = if skin.is_solid() && skin.line.is_none() {
                    long
                } else {
                    corners
                };
                let page = drawn.map(|corner| space.page(corner));
                let shade = if space.is_seen(corners[0], up) {
                    space.shade(up)
                } else {
                    space.shade(up.map(|part| -part)).min(-0.2)
                };
                skin.mark(&page, shade, &mut marks);
                // It is as thick as a card.
                let near = stage.share(2, space.sides(2).1);
                let front = if near < 0.5 { [0, 1] } else { [3, 2] };
                let [a, b] = front.map(|corner| page[corner]);
                let thick = 1.5;
                skin.mark(
                    &[a, b, (b.0, b.1 + thick), (a.0, a.1 + thick)],
                    -0.28,
                    &mut marks,
                );
                let (low, high) = ends(&corners);
                self.pieces.add(space, false, low, high, marks);
            }
            for (i, along, _, top) in points {
                let at = stage.place(*along, *top, (row.0 + row.1) / 2.0);
                let (x, y) = space.page(at);
                self.spot(s, *i, Anchor::Dot { x, y, radius: 0.0 });
            }
        }
    }

    fn areas(&mut self, areas: &Areas) {
        let stacked = areas.grouping != Grouping::Standard;
        let edges = self.edges(stacked);
        self.drop_lines(&areas.drop_lines, &edges);
        let stage = self.stage;
        let space = &stage.space;
        let many = rows(self.group) > 1;
        for (s, points) in edges.iter().enumerate() {
            let row = self.row(if many { s } else { 0 });
            let (Some(first), Some(last)) = (points.first(), points.last()) else {
                continue;
            };
            let skin = self.skin(s, None, false);
            let plain = Skin {
                part: skin.part,
                fill: skin.fill.clone(),
                line: None,
                effects: Effects::default(),
            };
            let near = stage.share(2, space.sides(2).1);
            let (front, back) = if near < 0.5 { row } else { (row.1, row.0) };
            let page = |along: f64, up: f64, into: f64| space.page(stage.place(along, up, into));
            let outline = |into: f64| -> Vec<(f32, f32)> {
                let top = points.iter().map(|(_, along, _, top)| (*along, *top));
                let foot = points
                    .iter()
                    .rev()
                    .map(|(_, along, foot, _)| (*along, *foot));
                top.chain(foot)
                    .map(|(along, up)| page(along, up, into))
                    .collect()
            };
            let mut marks = Vec::new();
            // Its upper side, piece by piece from the far end: each a little
            // longer than it is, under the next.
            let bleed = if skin.is_solid() {
                0.4 / f64::from(space.front().width)
            } else {
                0.0
            };
            let mut tops: Vec<(f64, Vec<Mark>)> = Vec::new();
            for pair in points.windows(2) {
                let ((_, a0, _, v0), (_, a1, _, v1)) = (pair[0], pair[1]);
                let corners = [
                    stage.place(a0, v0, front),
                    stage.place(a1, v1, front),
                    stage.place(a1, v1, back),
                    stage.place(a0, v0, back),
                ];
                let mut up = normal(&corners);
                if up[1] < 0.0 {
                    up = up.map(|part| -part);
                }
                if !space.is_seen(corners[0], up) {
                    continue;
                }
                let more = (v1 - v0) / (a1 - a0).max(1e-9) * bleed;
                let drawn = [
                    page(a0 - bleed, v0 - more, front),
                    page(a1 + bleed, v1 + more, front),
                    page(a1 + bleed, v1 + more, back),
                    page(a0 - bleed, v0 - more, back),
                ];
                let mut own = Vec::new();
                plain.mark(&drawn, space.shade(up), &mut own);
                let (low, high) = ends(&corners);
                tops.push((space.distance(low, high)[0], own));
            }
            tops.sort_by(|a, b| b.0.total_cmp(&a.0));
            marks.extend(tops.into_iter().flat_map(|(_, marks)| marks));
            // The end one sees, and its front.
            for ((_, along, foot, top), out) in [(first, -1.0), (last, 1.0)] {
                let outward = [out, 0.0, 0.0];
                if (top - foot).abs() > 1e-9
                    && space.is_seen(stage.place(*along, *top, front), outward)
                {
                    let corners = [
                        page(*along, *foot, front),
                        page(*along, *top, front),
                        page(*along, *top, back),
                        page(*along, *foot, back),
                    ];
                    skin.mark(&corners, space.shade(outward), &mut marks);
                }
            }
            skin.mark(&outline(front), 0.0, &mut marks);
            // Areas on each other are drawn from the lowest up.
            let depth = [
                stage.place(first.1, 0.0, row.0),
                stage.place(last.1, 1.0, row.1),
            ];
            let (low, high) = ends(&depth);
            self.pieces.add(space, false, low, high, marks);
            for (i, along, foot, top) in points {
                let (x, y) = page(*along, (foot + top) / 2.0, front);
                self.spot(s, *i, Anchor::Within { x, y });
            }
        }
    }
}

impl Rulers {
    /// How far up the axis of values the ground is.
    fn floor_of(&self, made: &[Option<Ruler>], group: &Group) -> f64 {
        let ruler = |i: usize| {
            let index = self.index_of(*group.axes.get(i)?)?;
            Some((&self.axes[index], made.get(index)?.as_ref()?))
        };
        match (ruler(0), ruler(1)) {
            (Some((along, _)), Some((_, up))) if !matches!(group.kind, Kind::Surface(_)) => {
                up.crossing(along.crosses)
            }
            _ => 0.0,
        }
    }
}
