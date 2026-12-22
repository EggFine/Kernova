//! Surfaces: the values as the height of a sheet over categories and
//! series, in bands of colour; and the same seen from above.

use super::{Scene, Skin, ends, lit};
use crate::axes::{self, Rulers};
use crate::layout::{Layout, push_shape};
use crate::legend::Key;
use crate::look::{self, POINT};
use crate::model::{Chart, Group, Kind, Surface};
use crate::picture::{Mark, Part, SeriesAt};
use crate::scale::Scale;
use crate::space::{Vec3, middle, normal};
use kernova_drawing::style::{Cap, Effects, Fill, Join, Outline};
use kernova_drawing::{Color, Path, Rect, Share, ThemeSlot};

/// A corner of the sheet: along, up and into the box, as shares.
type Corner = [f64; 3];

/// The heights between which each band is, from the lowest.
fn levels(scale: &Scale) -> Vec<f64> {
    let mut ticks = scale.ticks();
    if ticks
        .last()
        .is_some_and(|last| *last < scale.max * (1.0 - 1e-9) - 1e-12)
    {
        ticks.push(scale.max);
    }
    ticks
}

/// How a band is filled and lined.
fn band(
    chart: &Chart,
    surface: &Surface,
    dark: bool,
    k: usize,
    count: usize,
) -> (Color, Fill, Option<Outline>) {
    let own = surface.bands.get(k);
    let color = match own.and_then(|look| look.fill.as_ref()) {
        Some(Fill::Solid(color)) => *color,
        _ if surface.graded => graded(chart, dark, k, count),
        _ => look::series_color(chart, k),
    };
    let fill = own
        .and_then(|look| look.fill.clone())
        .unwrap_or_else(|| color.into());
    let line = own
        .and_then(|look| look.line.clone())
        .and_then(look::visible);
    (color, fill, line)
}

/// One colour's steps from what is nearly the page to what stands out the
/// most.
fn graded(chart: &Chart, dark: bool, k: usize, count: usize) -> Color {
    let base = look::series_color(chart, 0);
    let share = if count > 1 {
        k as f32 / (count - 1) as f32
    } else {
        0.6
    };
    if dark {
        // From deep to bright.
        lit(base, -0.55 + share * 1.05)
    } else {
        lit(base, 0.74 - share * 1.12)
    }
}

fn is_dark(layout: &Layout) -> bool {
    let palette = layout.env.palette;
    let paper = Color::theme(ThemeSlot::Background1).resolved(palette);
    palette.readable_on(paper) == Color::theme(ThemeSlot::Light1)
}

/// Settles how the axis of values of a surface is divided, before the
/// legend names its bands: they are the same however large the plot turns
/// out to be.
pub(crate) fn settle(layout: &Layout, rulers: &mut Rulers, room: Rect) {
    let Some(group) = layout
        .chart
        .groups
        .iter()
        .find(|group| matches!(group.kind, Kind::Surface(_)))
    else {
        return;
    };
    let Some(index) = group.axes.get(1).and_then(|id| rulers.index_of(*id)) else {
        return;
    };
    let likely = Rect::new(0.0, 0.0, room.width * 0.8, room.height * 0.7);
    let scale = rulers.measure(layout, likely).into_iter().nth(index);
    if let Some(scale) = scale.flatten().and_then(|ruler| ruler.scale().cloned()) {
        let axis = &mut rulers.axes[index];
        axis.min = Some(scale.min);
        axis.max = Some(scale.max);
        axis.major = Some(scale.major);
    }
}

/// The bands of a surface for its legend: from the lowest.
pub(crate) fn band_keys(
    layout: &Layout,
    rulers: &Rulers,
    group: &Group,
    surface: &Surface,
) -> Vec<(String, Key)> {
    let Some(index) = group.axes.get(1).and_then(|id| rulers.index_of(*id)) else {
        return Vec::new();
    };
    let made = rulers.measure(layout, Rect::new(0.0, 0.0, layout.width, layout.height));
    let Some(scale) = made
        .into_iter()
        .nth(index)
        .flatten()
        .and_then(|ruler| ruler.scale().cloned())
    else {
        return Vec::new();
    };
    let levels = levels(&scale);
    let axis = &rulers.axes[index];
    let format = axis.format.clone().unwrap_or_else(|| {
        let series = group.series.first();
        series.map_or(String::new(), |series| series.values.format.clone())
    });
    let count = levels.len().saturating_sub(1);
    let says = |value: f64| axes::label_of(layout, axis, &format, value);
    (0..count)
        .map(|k| {
            let (color, fill, line) = band(layout.chart, surface, is_dark(layout), k, count);
            let key = if surface.wireframe {
                Key::Line(Some(line.unwrap_or_else(|| wire(color))), None)
            } else {
                Key::Patch(fill, line)
            };
            let name = format!("{}\u{2013}{}", says(levels[k]), says(levels[k + 1]));
            (name, key)
        })
        .collect()
}

fn wire(color: Color) -> Outline {
    Outline {
        cap: Cap::Round,
        join: Join::Round,
        ..Outline::new(color, 5 * POINT / 4)
    }
}

/// The part of a flat piece that is between two heights.
fn between(piece: &[Corner], low: f64, high: f64) -> Vec<Corner> {
    let cut = |piece: &[Corner], at: f64, above: bool| -> Vec<Corner> {
        let inside = |corner: &Corner| (corner[1] >= at) == above || corner[1] == at;
        let mut kept = Vec::with_capacity(piece.len() + 1);
        for (i, a) in piece.iter().enumerate() {
            let b = &piece[(i + 1) % piece.len()];
            if inside(a) {
                kept.push(*a);
            }
            if inside(a) != inside(b) {
                let share = (at - a[1]) / (b[1] - a[1]);
                kept.push(std::array::from_fn(|axis| {
                    a[axis] + (b[axis] - a[axis]) * share
                }));
            }
        }
        kept
    };
    let kept = cut(piece, low, true);
    if kept.len() < 3 {
        return Vec::new();
    }
    let kept = cut(&kept, high, false);
    if kept.len() < 3 { Vec::new() } else { kept }
}

impl Scene<'_> {
    /// Draws a surface. What is seen from above only goes on the ground.
    pub(super) fn surface(&mut self, surface: &Surface, ground: &mut Vec<Mark>) {
        let Some(scale) = self.plane.up.scale().cloned() else {
            return;
        };
        let count = crate::data::count(self.group);
        let deep = self.group.series.len();
        let heights: Vec<Vec<Option<f64>>> = self
            .group
            .series
            .iter()
            .map(|series| {
                (0..count)
                    .map(|i| {
                        let value = series.values.get(i).unwrap_or(0.0);
                        self.plane.up_of(value).map(|share| share.clamp(0.0, 1.0))
                    })
                    .collect()
            })
            .collect();
        let corner = |i: usize, s: usize| -> Option<Corner> {
            let along = self.plane.along.bands()?.of_point(i)?;
            Some([
                along,
                *heights.get(s)?.get(i)?.as_ref()?,
                self.into.center(s as f64),
            ])
        };
        let mut cells = Vec::new();
        for s in 0..deep.saturating_sub(1) {
            for i in 0..count.saturating_sub(1) {
                let corners = [
                    corner(i, s),
                    corner(i + 1, s),
                    corner(i + 1, s + 1),
                    corner(i, s + 1),
                ];
                if let [Some(a), Some(b), Some(c), Some(d)] = corners {
                    cells.push((s, [a, b, c, d]));
                }
            }
        }
        let shares: Vec<f64> = levels(&scale)
            .into_iter()
            .map(|value| scale.share_within(value))
            .collect();
        let bands = shares.len().saturating_sub(1);
        let looks: Vec<(Color, Fill, Option<Outline>)> = (0..bands)
            .map(|k| band(self.layout.chart, surface, is_dark(self.layout), k, bands))
            .collect();
        let ordered = |k: usize| {
            let (a, b) = (shares[k], shares[k + 1]);
            (a.min(b), a.max(b))
        };
        match (surface.contour, surface.wireframe) {
            (true, false) => self.regions(&cells, &shares, &looks, ground),
            (true, true) => self.isolines(&cells, &shares, &looks, ground),
            (false, true) => {
                // Every line of the grid, in the colour of the band it is
                // in: nothing hides anything.
                let mut paths = vec![Path::new(); bands];
                let mut lines: Vec<(Corner, Corner)> = Vec::new();
                for s in 0..deep {
                    for i in 0..count {
                        for next in [corner(i + 1, s), corner(i, s + 1)] {
                            if let (Some(a), Some(b)) = (corner(i, s), next) {
                                lines.push((a, b));
                            }
                        }
                    }
                }
                for (a, b) in lines {
                    for (k, path) in paths.iter_mut().enumerate() {
                        let (low, high) = ordered(k);
                        let Some((from, to)) = stretch(a, b, low, high) else {
                            continue;
                        };
                        let [from, to] = [from, to].map(|at| self.page(at));
                        path.move_to(from.0, from.1).line_to(to.0, to.1);
                    }
                }
                let mut marks = Vec::new();
                for (path, (color, _, line)) in paths.into_iter().zip(looks) {
                    let line = line.unwrap_or_else(|| wire(color));
                    let part = Part::Series(self.at(0));
                    push_shape(
                        &mut marks,
                        part,
                        path,
                        Fill::None,
                        Some(line),
                        Effects::default(),
                    );
                }
                self.pieces.add(
                    &self.stage.space,
                    false,
                    [0.0; 3],
                    self.stage.space.size,
                    marks,
                );
            }
            (false, false) => {
                for (s, cell) in cells {
                    self.sheet(
                        s,
                        &cell,
                        &(0..bands).map(ordered).collect::<Vec<_>>(),
                        &looks,
                    );
                }
            }
        }
    }

    fn page(&self, [along, up, into]: Corner) -> (f32, f32) {
        self.stage.space.page(self.stage.place(along, up, into))
    }

    /// One cell of the sheet: four pieces about its middle, each in the
    /// bands it goes through.
    fn sheet(
        &mut self,
        s: usize,
        cell: &[Corner; 4],
        bands: &[(f64, f64)],
        looks: &[(Color, Fill, Option<Outline>)],
    ) {
        let space = &self.stage.space;
        let part = Part::Series(SeriesAt {
            group: self.index,
            series: s,
        });
        let world = |[along, up, into]: Corner| -> Vec3 { self.stage.place(along, up, into) };
        let mut quarters: Vec<(f64, Vec<Mark>)> = Vec::new();
        for piece in pieces_of(cell) {
            let corners: Vec<Vec3> = piece.iter().map(|corner| world(*corner)).collect();
            let mut up = normal(&corners);
            if up[1] < 0.0 {
                up = up.map(|part| -part);
            }
            let shade = if space.is_seen(corners[0], up) {
                space.shade(up) - space.shade([0.0, 1.0, 0.0]) * 0.6
            } else {
                -0.34
            };
            let mut marks = Vec::new();
            for ((low, high), (_, fill, line)) in bands.iter().zip(looks) {
                let kept = between(&piece, *low, *high);
                if kept.is_empty() {
                    continue;
                }
                let page: Vec<(f32, f32)> = kept.iter().map(|at| self.page(*at)).collect();
                let skin = Skin {
                    part,
                    fill: fill.clone(),
                    line: line.clone(),
                    effects: Effects::default(),
                };
                let page = if skin.fill.is_opaque() {
                    grown(&page)
                } else {
                    page
                };
                skin.mark(&page, shade, &mut marks);
            }
            // Nearer by their middles, which tells the four apart.
            let at = middle(&corners);
            let [along, _, into] = space.distance(at, at);
            quarters.push((along.hypot(into), marks));
        }
        quarters.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut marks: Vec<Mark> = quarters.into_iter().flat_map(|(_, marks)| marks).collect();
        // The grid on it.
        let page: Vec<(f32, f32)> = cell.iter().map(|at| self.page(*at)).collect();
        let line = Outline {
            join: Join::Round,
            ..Outline::new(
                Color::theme(ThemeSlot::Background1).with_alpha(Share::of(0.4)),
                POINT / 2,
            )
        };
        push_shape(
            &mut marks,
            part,
            Path::polygon(&page),
            Fill::None,
            Some(line),
            Effects::default(),
        );
        let corners: Vec<Vec3> = cell.iter().map(|corner| world(*corner)).collect();
        let (low, high) = ends(&corners);
        self.pieces.add(space, false, low, high, marks);
    }

    /// Seen from above: each band with all that is higher, one over
    /// another, so that there are no seams.
    fn regions(
        &self,
        cells: &[(usize, [Corner; 4])],
        shares: &[f64],
        looks: &[(Color, Fill, Option<Outline>)],
        marks: &mut Vec<Mark>,
    ) {
        for (k, (_, fill, line)) in looks.iter().enumerate() {
            let mut path = Path::new();
            for (_, cell) in cells {
                for piece in pieces_of(cell) {
                    let kept = between(&piece, shares[k], 1.0);
                    if kept.is_empty() {
                        continue;
                    }
                    let page: Vec<(f32, f32)> = kept.iter().map(|at| self.page(*at)).collect();
                    path.extend(&Path::polygon(&page));
                }
            }
            let part = Part::Series(self.at(0));
            push_shape(
                marks,
                part,
                path,
                fill.clone(),
                line.clone(),
                Effects::default(),
            );
        }
        let paper = Outline::new(
            Color::theme(ThemeSlot::Background1).with_alpha(Share::of(0.55)),
            POINT * 3 / 4,
        );
        let lines = vec![paper; shares.len()];
        self.levels_of(cells, shares, &lines, marks);
    }

    /// Seen from above, lines only.
    fn isolines(
        &self,
        cells: &[(usize, [Corner; 4])],
        shares: &[f64],
        looks: &[(Color, Fill, Option<Outline>)],
        marks: &mut Vec<Mark>,
    ) {
        let lines: Vec<Outline> = looks
            .iter()
            .map(|(color, _, line)| line.clone().unwrap_or_else(|| wire(*color)))
            .collect();
        self.levels_of(cells, shares, &lines, marks);
    }

    /// The lines that are as high as each band's foot.
    fn levels_of(
        &self,
        cells: &[(usize, [Corner; 4])],
        shares: &[f64],
        lines: &[Outline],
        marks: &mut Vec<Mark>,
    ) {
        for (at, line) in shares.iter().zip(lines).skip(1) {
            let mut path = Path::new();
            for (_, cell) in cells {
                for piece in pieces_of(cell) {
                    let mut ends = Vec::new();
                    for (i, a) in piece.iter().enumerate() {
                        let b = &piece[(i + 1) % piece.len()];
                        if (a[1] >= *at) != (b[1] >= *at) {
                            let share = (at - a[1]) / (b[1] - a[1]);
                            ends.push(self.page(std::array::from_fn(|axis| {
                                a[axis] + (b[axis] - a[axis]) * share
                            })));
                        }
                    }
                    if let [from, to] = ends[..] {
                        path.move_to(from.0, from.1).line_to(to.0, to.1);
                    }
                }
            }
            let part = Part::Series(self.at(0));
            push_shape(
                marks,
                part,
                path,
                Fill::None,
                Some(line.clone()),
                Effects::default(),
            );
        }
    }
}

/// A cell in four pieces about its middle, so that neither of its
/// diagonals is a ridge.
fn pieces_of(cell: &[Corner; 4]) -> [[Corner; 3]; 4] {
    let middle: Corner =
        std::array::from_fn(|axis| cell.iter().map(|corner| corner[axis]).sum::<f64>() / 4.0);
    std::array::from_fn(|i| [cell[i], cell[(i + 1) % 4], middle])
}

/// The stretch of a line that is between two heights.
fn stretch(a: Corner, b: Corner, low: f64, high: f64) -> Option<(Corner, Corner)> {
    let rise = b[1] - a[1];
    let at = |share: f64| -> Corner {
        std::array::from_fn(|axis| a[axis] + (b[axis] - a[axis]) * share)
    };
    if rise.abs() < 1e-12 {
        let top = high >= 1.0 - 1e-9;
        return (a[1] >= low && (a[1] < high || (top && a[1] <= high))).then_some((a, b));
    }
    let (from, to) = ((low - a[1]) / rise, (high - a[1]) / rise);
    let (from, to) = (from.min(to).max(0.0), from.max(to).min(1.0));
    (to - from > 1e-9).then(|| (at(from), at(to)))
}

/// A little larger all around, so that no seam shows between neighbours.
fn grown(corners: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let count = corners.len() as f32;
    let (x, y) = corners.iter().fold((0.0, 0.0), |sum, at| {
        (sum.0 + at.0 / count, sum.1 + at.1 / count)
    });
    corners
        .iter()
        .map(|(px, py)| {
            let (dx, dy) = (px - x, py - y);
            let far = dx.hypot(dy).max(1e-3);
            (px + dx / far * 0.45, py + dy / far * 0.45)
        })
        .collect()
}
