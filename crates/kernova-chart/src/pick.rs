//! Picking a part of a chart: what a click, the arrow keys and Esc make the
//! picked part, what shows that it is, what Delete takes away, and where a
//! drag puts it. Nothing here depends on a window.

use crate::labels::{Anchor, Spot, labels_of};
use crate::model::{Chart, Kind, Place, Run, Series, Title, Words};
use crate::picture::{Ink, Part, Picture, SeriesAt};
use kernova_drawing::{Rect, Segment};
use std::collections::BTreeSet;

/// The most points of a series that get dots: with more, every so many do.
const MOST_DOTTED: usize = 40;
/// How far a frame is from the words in it.
const ROOM: f32 = 3.0;

/// Which way an arrow key goes: up and down from one part to the next, left
/// and right among what a part is made of, as in Excel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Up,
    Down,
    Left,
    Right,
}

/// What shows that a part is picked, in the chart's points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around {
    pub frames: Vec<Rect>,
    /// Round dots, on the points of a series or the ends of a line.
    pub dots: Vec<(f32, f32)>,
    /// Whether its frame can be pulled to another size.
    pub sizes: bool,
}

impl Part {
    /// The series it is of, when it is the series or one of its points.
    pub fn drawn_series(self) -> Option<SeriesAt> {
        match self {
            Part::Series(at) | Part::Point(at, _) => Some(at),
            _ => None,
        }
    }

    /// What it is one of: a point's series, a label's labels, an entry's
    /// legend.
    pub fn whole(self) -> Part {
        match self {
            Part::Point(at, _) => Part::Series(at),
            Part::Label(at, _) => Part::Labels(at),
            Part::LegendEntry(_) => Part::Legend,
            other => other,
        }
    }

    /// What Esc goes to: what it is one of, then the chart, then nothing
    /// in it.
    pub fn outer(self) -> Option<Part> {
        match self.whole() {
            Part::Area => None,
            whole if whole == self => Some(Part::Area),
            whole => Some(whole),
        }
    }

    /// Whether its frame can be dragged to another place.
    pub fn moves(self) -> bool {
        matches!(
            self,
            Part::Title
                | Part::Legend
                | Part::PlotArea
                | Part::AxisTitle(_)
                | Part::DisplayUnits(_)
                | Part::Label(..)
                | Part::TrendlineLabel(..)
        )
    }
}

impl Picture {
    /// The part that is pointed at. Words count with the room between them,
    /// and what no other part has is the plot's or the chart's.
    pub fn part_under(&self, x: f32, y: f32, reach: f32) -> Part {
        let hit = self.part_at(x, y, reach).unwrap_or(Part::Area);
        let ground = matches!(
            hit,
            Part::Area
                | Part::PlotArea
                | Part::Walls
                | Part::MajorGridlines(_)
                | Part::MinorGridlines(_)
        );
        if !ground {
            return hit;
        }
        let boxed = self.boxes.iter().rev();
        let mut boxed = boxed.filter(|(_, at)| at.grow(ROOM).contains(x, y));
        if let Some((part, _)) = boxed.next() {
            return *part;
        }
        let mut words: Vec<(Part, Rect)> = Vec::new();
        for mark in &self.marks {
            let part = match mark.part {
                part @ (Part::Axis(_) | Part::AxisTitle(_) | Part::DisplayUnits(_)) => part,
                part @ Part::DataTable => part,
                _ => continue,
            };
            if matches!(mark.ink, Ink::Shape { .. }) && matches!(part, Part::Axis(_)) {
                continue;
            }
            let Some(at) = mark.bounds() else { continue };
            match words.iter_mut().find(|(other, _)| *other == part) {
                Some((_, all)) => *all = all.union(at),
                None => words.push((part, at)),
            }
        }
        let mut words = words.into_iter().rev();
        if let Some((part, _)) = words.find(|(_, at)| at.grow(1.0).contains(x, y)) {
            return part;
        }
        match hit {
            Part::Area if self.plot.contains(x, y) => Part::PlotArea,
            hit => hit,
        }
    }

    /// What a click picks while `picked` is: a series first and one of its
    /// points with the next click, and the same for labels and a legend's
    /// entries.
    pub fn click(&self, picked: Option<Part>, x: f32, y: f32, reach: f32) -> Part {
        let under = self.part_under(x, y, reach);
        if picked.map(Part::whole) != Some(under.whole()) {
            return under.whole();
        }
        match under {
            // A line or an area, on which the nearest point is meant.
            Part::Series(at) => {
                let away = |spot: &&Spot| {
                    let (to_x, to_y) = spot.anchor.middle();
                    (to_x - x).hypot(to_y - y)
                };
                let spots = self.spots.iter().filter(|spot| spot.at == at);
                let nearest = spots.min_by(|a, b| away(a).total_cmp(&away(b)));
                nearest.map_or(under, |spot| Part::Point(at, spot.point))
            }
            under => under,
        }
    }

    /// The parts the arrow keys go through, in turn.
    pub fn parts(&self) -> Vec<Part> {
        let mut found: BTreeSet<(usize, usize, usize, usize)> = BTreeSet::new();
        let mut parts = Vec::new();
        let boxed = self.boxes.iter().map(|(part, _)| *part);
        let all = [Part::Area, Part::PlotArea].into_iter().chain(boxed);
        for part in all.chain(self.marks.iter().map(|mark| mark.part)) {
            let part = part.whole();
            if found.insert(order(part)) {
                parts.push(part);
            }
        }
        parts.sort_by_key(|part| order(*part));
        parts
    }

    /// What a part is made of: a series' points, a legend's entries.
    fn inside(&self, whole: Part) -> Vec<Part> {
        let mut found = BTreeSet::new();
        if let Part::Series(at) = whole {
            let points = self.spots.iter().filter(|spot| spot.at == at);
            found.extend(points.map(|spot| spot.point));
        }
        for mark in &self.marks {
            match (whole, mark.part) {
                (Part::Series(at), Part::Point(of, i)) | (Part::Labels(at), Part::Label(of, i))
                    if at == of =>
                {
                    found.insert(i);
                }
                (Part::Legend, Part::LegendEntry(i)) => {
                    found.insert(i);
                }
                _ => {}
            }
        }
        let one = |i: usize| match whole {
            Part::Series(at) => Part::Point(at, i),
            Part::Labels(at) => Part::Label(at, i),
            _ => Part::LegendEntry(i),
        };
        found.into_iter().map(one).collect()
    }

    /// What an arrow key picks from `picked`.
    pub fn step(&self, picked: Part, step: Step) -> Part {
        let ring = |parts: &[Part], from: Part, on: bool| {
            let count = parts.len();
            let at = parts.iter().position(|part| *part == from).unwrap_or(0);
            parts[(at + if on { 1 } else { count - 1 }) % count]
        };
        let whole = picked.whole();
        let mut inside = match step {
            Step::Left | Step::Right => self.inside(whole),
            _ => Vec::new(),
        };
        if inside.is_empty() {
            let on = matches!(step, Step::Up | Step::Right);
            return ring(&self.parts(), whole, on);
        }
        // Round through the whole again.
        inside.insert(0, whole);
        ring(&inside, picked, step == Step::Right)
    }

    /// The words of a part as they are drawn, one line after another.
    pub fn words_of(&self, part: Part) -> String {
        let marks = self.marks.iter().filter(|mark| mark.part == part);
        let lines = marks.filter_map(|mark| match &mark.ink {
            Ink::Text { text, .. } => Some(text.as_str()),
            Ink::Shape { .. } => None,
        });
        lines.collect()
    }

    /// How large a part's words are, in points.
    pub fn letters_of(&self, part: Part) -> Option<f32> {
        let mut marks = self.marks.iter().filter(|mark| mark.part == part);
        marks.find_map(|mark| match &mark.ink {
            Ink::Text { font, .. } => Some(font.size),
            Ink::Shape { .. } => None,
        })
    }

    /// The box of a part.
    pub fn frame_of(&self, part: Part) -> Option<Rect> {
        if part == Part::PlotArea {
            return Some(self.plot);
        }
        let boxed = self.boxes.iter().find(|(of, _)| *of == part);
        boxed
            .map(|(_, at)| *at)
            .or_else(|| self.bounds_of(part))
            .map(|at| at.grow(ROOM))
    }

    /// What shows that a part is picked.
    pub fn around(&self, part: Part) -> Around {
        let frame = |sizes| Around {
            frames: self.frame_of(part).into_iter().collect(),
            sizes,
            ..Around::default()
        };
        let dots = |dots: Vec<(f32, f32)>| Around {
            dots,
            ..Around::default()
        };
        match part {
            Part::Area => Around::default(),
            Part::PlotArea | Part::Legend => frame(true),
            Part::Labels(_) => Around {
                frames: fewer(self.inside(part))
                    .filter_map(|label| self.frame_of(label))
                    .collect(),
                ..Around::default()
            },
            Part::Series(at) | Part::Point(at, _) => {
                let one = match part {
                    Part::Point(_, point) => Some(point),
                    _ => None,
                };
                let is_it =
                    |of: SeriesAt, point: usize| of == at && one.is_none_or(|one| one == point);
                let spots = self.spots.iter();
                let spots: Vec<&Spot> = spots.filter(|spot| is_it(spot.at, spot.point)).collect();
                if !spots.is_empty() {
                    let all = fewer(spots).flat_map(|spot| spot.anchor.corners());
                    let seen = self.plot.grow(1.0);
                    return dots(all.filter(|(x, y)| seen.contains(*x, *y)).collect());
                }
                let marks = self.marks.iter().filter(|mark| match mark.part {
                    Part::Point(of, point) => is_it(of, point),
                    Part::Series(of) => of == at && one.is_none(),
                    _ => false,
                });
                let boxes = marks.filter_map(|mark| mark.bounds()).collect();
                dots(fewer(boxes).flat_map(corners).collect())
            }
            Part::UpBars(_) | Part::DownBars(_) | Part::Walls => {
                let marks = self.marks.iter().filter(|mark| mark.part == part);
                let boxes = marks.filter_map(|mark| mark.bounds()).collect();
                dots(fewer(boxes).flat_map(corners).collect())
            }
            Part::MajorGridlines(_)
            | Part::MinorGridlines(_)
            | Part::Trendline(..)
            | Part::ErrorBars(..)
            | Part::LeaderLines(_)
            | Part::DropLines(_)
            | Part::HighLowLines(_)
            | Part::SeriesLines(_) => {
                let marks = self.marks.iter().filter(|mark| mark.part == part);
                let ends = marks.filter_map(|mark| match &mark.ink {
                    Ink::Shape { path, .. } => Some(ends(&path.segments)),
                    Ink::Text { .. } => None,
                });
                dots(fewer(ends.flatten().collect()).flatten().collect())
            }
            _ => frame(false),
        }
    }
}

impl Anchor {
    /// Where the point itself is.
    fn middle(&self) -> (f32, f32) {
        match *self {
            Anchor::Bar { rect, .. } => rect.center(),
            Anchor::Dot { x, y, .. } | Anchor::Spoke { x, y, .. } | Anchor::Within { x, y } => {
                (x, y)
            }
            Anchor::Slice {
                inner,
                outer,
                angle,
                ..
            } => self.on_slice((inner + outer) / 2.0, angle),
        }
    }

    fn on_slice(&self, radius: f32, angle: f32) -> (f32, f32) {
        let Anchor::Slice { x, y, lying, .. } = *self else {
            return self.middle();
        };
        let (sin, cos) = angle.to_radians().sin_cos();
        (x + radius * cos, y + radius * sin * lying.squash)
    }

    /// What marks the point: a bar's corners, the ends of a slice's edge.
    fn corners(&self) -> Vec<(f32, f32)> {
        match *self {
            Anchor::Bar { rect, .. } => corners(rect).collect(),
            Anchor::Slice {
                inner,
                outer,
                angle,
                sweep,
                ..
            } => {
                let half = sweep / 2.0;
                let mut out = vec![
                    self.on_slice(outer, angle - half),
                    self.on_slice(outer, angle),
                    self.on_slice(outer, angle + half),
                    self.on_slice(inner, angle - half),
                ];
                if inner > 0.0 {
                    out.push(self.on_slice(inner, angle + half));
                }
                out
            }
            _ => vec![self.middle()],
        }
    }
}

fn corners(at: Rect) -> impl Iterator<Item = (f32, f32)> {
    let (right, bottom) = (at.right(), at.bottom());
    [(at.x, at.y), (right, at.y), (right, bottom), (at.x, bottom)].into_iter()
}

/// The first and the last place of each line in a path.
fn ends(segments: &[Segment]) -> Vec<[(f32, f32); 2]> {
    let mut out: Vec<[(f32, f32); 2]> = Vec::new();
    for segment in segments {
        match *segment {
            Segment::MoveTo(x, y) => out.push([(x, y); 2]),
            Segment::LineTo(x, y) | Segment::CubicTo(.., x, y) => {
                if let Some(line) = out.last_mut() {
                    line[1] = (x, y);
                }
            }
            Segment::Close => {}
        }
    }
    out
}

/// Not more than get dots, spread evenly.
fn fewer<T>(all: Vec<T>) -> impl Iterator<Item = T> {
    let every = all.len().div_ceil(MOST_DOTTED).max(1);
    all.into_iter().step_by(every)
}

/// The place of a part among all, for the arrow keys.
fn order(part: Part) -> (usize, usize, usize, usize) {
    let of = |at: SeriesAt, place: usize, one: usize| (4 + at.group, 10 + at.series, place, one);
    match part {
        Part::Area => (0, 0, 0, 0),
        Part::PlotArea => (0, 1, 0, 0),
        Part::Walls => (0, 2, 0, 0),
        Part::Title => (1, 0, 0, 0),
        Part::Legend | Part::LegendEntry(_) => (1, 1, 0, 0),
        Part::DataTable => (1, 2, 0, 0),
        Part::Axis(i) => (2, i, 0, 0),
        Part::AxisTitle(i) => (2, i, 1, 0),
        Part::DisplayUnits(i) => (2, i, 2, 0),
        Part::MajorGridlines(i) => (2, i, 3, 0),
        Part::MinorGridlines(i) => (2, i, 4, 0),
        Part::Series(at) | Part::Point(at, _) => of(at, 0, 0),
        Part::Labels(at) | Part::Label(at, _) => of(at, 1, 0),
        Part::LeaderLines(at) => of(at, 2, 0),
        Part::Trendline(at, i) => of(at, 3, i * 2),
        Part::TrendlineLabel(at, i) => of(at, 3, i * 2 + 1),
        Part::ErrorBars(at, i) => of(at, 4, i),
        Part::DropLines(g) => (4 + g, 0, 0, 0),
        Part::HighLowLines(g) => (4 + g, 1, 0, 0),
        Part::UpBars(g) => (4 + g, 2, 0, 0),
        Part::DownBars(g) => (4 + g, 3, 0, 0),
        Part::SeriesLines(g) => (4 + g, 4, 0, 0),
    }
}

impl Chart {
    /// The title a part is: the chart's, an axis's, or the one that says
    /// what an axis is counted in.
    pub fn title_at(&self, part: Part) -> Option<&Title> {
        match part {
            Part::Title => self.title.as_ref(),
            Part::AxisTitle(i) => self.axes.get(i)?.title.as_ref(),
            Part::DisplayUnits(i) => self.axes.get(i)?.units.as_ref()?.label.as_ref(),
            _ => None,
        }
    }

    fn title_at_mut(&mut self, part: Part) -> Option<&mut Title> {
        match part {
            Part::Title => self.title.as_mut(),
            Part::AxisTitle(i) => self.axes.get_mut(i)?.title.as_mut(),
            Part::DisplayUnits(i) => self.axes.get_mut(i)?.units.as_mut()?.label.as_mut(),
            _ => None,
        }
    }

    /// Types `text` over the words of a title, all of it as its first
    /// letters are written. A title left without words goes.
    pub fn type_over(&mut self, part: Part, text: &str) -> bool {
        if text.trim().is_empty() {
            return self.remove(part);
        }
        let Some(title) = self.title_at_mut(part) else {
            return false;
        };
        let look = match &title.words {
            Words::Typed(runs) => runs.first().map(|run| run.look.clone()),
            _ => None,
        };
        title.words = Words::Typed(vec![Run {
            text: text.to_owned(),
            look: look.unwrap_or_default(),
        }]);
        true
    }

    fn at(&mut self, at: SeriesAt) -> Option<&mut Series> {
        self.groups.get_mut(at.group)?.series.get_mut(at.series)
    }

    /// Whether Delete takes a part away.
    pub fn can_remove(&self, part: Part) -> bool {
        self.clone().remove(part)
    }

    /// Takes a part out of the chart, and says whether there was one to
    /// take. The chart itself, its plot area and a single point stay: a
    /// point goes only with its cell.
    pub fn remove(&mut self, part: Part) -> bool {
        fn emptied<T>(thing: Option<&mut Option<T>>) -> bool {
            thing.is_some_and(|thing| thing.take().is_some())
        }
        fn out_of<T>(list: Option<&mut Vec<T>>, at: usize) -> bool {
            let list = list.filter(|list| at < list.len());
            list.map(|list| list.remove(at)).is_some()
        }
        match part {
            Part::Area | Part::PlotArea | Part::Walls | Part::Point(..) => false,
            Part::Title => self.title.take().is_some(),
            Part::Legend => self.legend.take().is_some(),
            Part::LegendEntry(entry) => {
                let entry = entry as u32;
                let Some(legend) = &mut self.legend else {
                    return false;
                };
                match legend.hidden.binary_search(&entry) {
                    Ok(_) => false,
                    Err(at) => {
                        legend.hidden.insert(at, entry);
                        true
                    }
                }
            }
            Part::DataTable => self.data_table.take().is_some(),
            Part::Axis(i) => {
                let axis = self.axes.get_mut(i).filter(|axis| !axis.deleted);
                axis.map(|axis| axis.deleted = true).is_some()
            }
            Part::AxisTitle(i) => emptied(self.axes.get_mut(i).map(|axis| &mut axis.title)),
            Part::DisplayUnits(i) => {
                let units = self.axes.get_mut(i).and_then(|axis| axis.units.as_mut());
                emptied(units.map(|units| &mut units.label))
            }
            Part::MajorGridlines(i) => {
                emptied(self.axes.get_mut(i).map(|axis| &mut axis.major_gridlines))
            }
            Part::MinorGridlines(i) => {
                emptied(self.axes.get_mut(i).map(|axis| &mut axis.minor_gridlines))
            }
            Part::Series(at) => self.remove_series(at),
            Part::Labels(at) => {
                let Some(group) = self.groups.get_mut(at.group) else {
                    return false;
                };
                // Labels of the whole group stay on its other series.
                if let Some(shared) = group.labels.take() {
                    for series in &mut group.series {
                        series.labels.get_or_insert_with(|| shared.clone());
                    }
                }
                let series = group.series.get_mut(at.series);
                emptied(series.map(|series| &mut series.labels))
            }
            Part::Label(at, point) => {
                let Some(group) = self.groups.get(at.group) else {
                    return false;
                };
                let Some(series) = group.series.get(at.series) else {
                    return false;
                };
                let Some(mut labels) = labels_of(group, series).cloned() else {
                    return false;
                };
                let label = labels.points.entry(point as u32).or_default();
                let was_there = !std::mem::replace(&mut label.deleted, true);
                if let Some(series) = self.at(at) {
                    series.labels = Some(labels);
                }
                was_there
            }
            Part::LeaderLines(at) => {
                let labels = self.at(at).and_then(|series| series.labels.as_mut());
                let own = emptied(labels.map(|labels| &mut labels.leader_lines));
                let group = self.groups.get_mut(at.group);
                let shared = group.and_then(|group| group.labels.as_mut());
                own || emptied(shared.map(|labels| &mut labels.leader_lines))
            }
            Part::Trendline(at, i) => out_of(self.at(at).map(|series| &mut series.trendlines), i),
            Part::ErrorBars(at, i) => out_of(self.at(at).map(|series| &mut series.errors), i),
            Part::TrendlineLabel(at, i) => {
                let line = self.at(at).and_then(|series| series.trendlines.get_mut(i));
                let line = line.filter(|line| line.show_equation || line.show_r_squared);
                line.map(|line| (line.show_equation, line.show_r_squared) = (false, false))
                    .is_some()
            }
            Part::DropLines(g)
            | Part::HighLowLines(g)
            | Part::UpBars(g)
            | Part::DownBars(g)
            | Part::SeriesLines(g) => {
                let Some(group) = self.groups.get_mut(g) else {
                    return false;
                };
                match (&mut group.kind, part) {
                    (Kind::Line(lines), Part::DropLines(_)) => lines.drop_lines.take().is_some(),
                    (Kind::Area(areas), Part::DropLines(_)) => areas.drop_lines.take().is_some(),
                    (Kind::Line(lines), Part::HighLowLines(_)) => {
                        lines.high_low_lines.take().is_some()
                    }
                    (Kind::Line(lines), Part::UpBars(_) | Part::DownBars(_)) => {
                        lines.up_down_bars.take().is_some()
                    }
                    (Kind::Bar(bars), _) => bars.series_lines.take().is_some(),
                    (Kind::PieOfPie(pie), _) => pie.series_lines.take().is_some(),
                    (Kind::Waterfall { connectors }, _) => std::mem::take(connectors),
                    _ => false,
                }
            }
        }
    }

    /// Takes a series out. Others keep their colours; a kind of chart left
    /// without series goes with the axes only it had, unless it is the last.
    fn remove_series(&mut self, at: SeriesAt) -> bool {
        let Some(group) = self.groups.get_mut(at.group) else {
            return false;
        };
        if at.series >= group.series.len() {
            // The line over sorted bins, without which they are a histogram.
            let Kind::Pareto(Some(bins)) = &group.kind else {
                return false;
            };
            group.kind = Kind::Histogram(*bins);
            return true;
        }
        let before = self.groups[..at.group].iter();
        let entry = before.map(|group| group.series.len()).sum::<usize>() + at.series;
        if let Some(legend) = &mut self.legend {
            let entry = entry as u32;
            legend.hidden.retain(|hidden| *hidden != entry);
            for hidden in &mut legend.hidden {
                *hidden -= u32::from(*hidden > entry);
            }
        }
        self.groups[at.group].series.remove(at.series);
        if self.groups[at.group].series.is_empty() && self.groups.len() > 1 {
            let gone = self.groups.remove(at.group);
            let groups = &self.groups;
            let used = |id: u32| groups.iter().any(|group| group.axes.contains(&id));
            self.axes
                .retain(|axis| !gone.axes.contains(&axis.id) || used(axis.id));
        }
        true
    }

    /// Puts a part whose box is `from` where a drag has it, `to`, both in
    /// the points of a chart as large as `picture`. The places are kept as
    /// shares of the chart, so that they go with its size.
    pub fn put(&mut self, picture: &Picture, part: Part, from: Rect, to: Rect) -> bool {
        let (width, height) = (picture.width, picture.height);
        if !(width > 0.0 && height > 0.0) || from == to {
            return false;
        }
        let edge = |at: Rect| Place {
            x: Some(at.x / width),
            y: Some(at.y / height),
            ..Place::default()
        };
        let sized = |at: Rect| Place {
            width: Some(at.width / width),
            height: Some(at.height / height),
            ..edge(at)
        };
        // Its frame is a little around it.
        let inner = to.grow(-ROOM);
        let resized = (from.width, from.height) != (to.width, to.height);
        match part {
            Part::Title | Part::AxisTitle(_) | Part::DisplayUnits(_) => {
                let title = self.title_at_mut(part);
                title.map(|title| title.place = Some(edge(inner))).is_some()
            }
            Part::Legend => {
                let Some(legend) = &mut self.legend else {
                    return false;
                };
                let had = legend.place.is_some_and(|place| place.width.is_some());
                legend.place = Some(if resized || had {
                    sized(inner)
                } else {
                    edge(inner)
                });
                true
            }
            Part::PlotArea => {
                self.plot_place = Some(Place {
                    inner: true,
                    ..sized(to)
                });
                true
            }
            Part::Label(at, point) => {
                let Some(group) = self.groups.get(at.group) else {
                    return false;
                };
                let Some(series) = group.series.get(at.series) else {
                    return false;
                };
                let Some(mut labels) = labels_of(group, series).cloned() else {
                    return false;
                };
                let label = labels.points.entry(point as u32).or_default();
                let was = label.place.filter(|place| place.moved);
                let was = was.map_or((0.0, 0.0), |place| {
                    (place.x.unwrap_or(0.0), place.y.unwrap_or(0.0))
                });
                label.place = Some(Place {
                    x: Some(was.0 + (to.x - from.x) / width),
                    y: Some(was.1 + (to.y - from.y) / height),
                    moved: true,
                    ..Place::default()
                });
                if let Some(series) = self.at(at) {
                    series.labels = Some(labels);
                }
                true
            }
            Part::TrendlineLabel(at, i) => {
                let line = self.at(at).and_then(|series| series.trendlines.get_mut(i));
                line.map(|line| line.label_place = Some(edge(inner)))
                    .is_some()
            }
            _ => false,
        }
    }
}
