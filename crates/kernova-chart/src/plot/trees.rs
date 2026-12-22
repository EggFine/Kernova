//! Treemaps and sunbursts: shares of a whole, and of its parts.

use super::Drawing;
use crate::layout::Layout;
use crate::look;
use crate::model::{Categories, Group, LabelLook, ParentLabels, Series, TextLook};
use crate::picture::{Mark, Part};
use crate::text::{Block, Flush, Hand};
use kernova_drawing::style::{Fill, Outline, points};
use kernova_drawing::{Color, Path, Rect, Rgba, ThemeSlot};

/// A part of the whole.
struct Node {
    name: String,
    value: f64,
    children: Vec<Node>,
    /// The first point it stands for: what is formatted when it is.
    point: usize,
    /// Which branch it grows on, which gives it its colour.
    root: usize,
}

/// The whole's parts, the largest first.
fn tree(series: &Series) -> Vec<Node> {
    let single;
    let levels: &[Vec<Option<String>>] = match &series.categories {
        Categories::Names { levels, .. } if !levels.is_empty() => levels,
        _ => {
            let count = series.values.values.len();
            single = [(0..count).map(|i| Some((i + 1).to_string())).collect()];
            &single
        }
    };
    let mut roots: Vec<Node> = Vec::new();
    // The names in force from the widest level in: an empty cell means the
    // one above it still holds.
    let mut current: Vec<String> = vec![String::new(); levels.len()];
    for (i, value) in series.values.values.iter().enumerate() {
        let value = value.unwrap_or(0.0).max(0.0);
        let mut depth = 0;
        for (d, level) in levels.iter().rev().enumerate() {
            let name = level.get(i).cloned().flatten().filter(|n| !n.is_empty());
            if let Some(name) = name {
                current[d] = name;
                for later in &mut current[d + 1..] {
                    later.clear();
                }
                depth = d + 1;
            } else if !current[d].is_empty() && d + 1 < levels.len() {
                depth = depth.max(d + 1);
            }
        }
        let mut nodes = &mut roots;
        for (d, name) in current[..depth].iter().enumerate() {
            if name.is_empty() {
                continue;
            }
            // A leaf is a point of its own, even under a name that is there
            // already.
            let leaf = d + 1 == depth;
            let known = nodes.iter().position(|node| node.name == *name);
            let at = match known.filter(|_| !leaf || levels.len() == 1) {
                Some(at) => at,
                None => {
                    nodes.push(Node {
                        name: name.clone(),
                        value: 0.0,
                        children: Vec::new(),
                        point: i,
                        root: 0,
                    });
                    nodes.len() - 1
                }
            };
            nodes[at].value += value;
            nodes = &mut nodes[at].children;
        }
    }
    for (root, node) in roots.iter_mut().enumerate() {
        color(node, root);
    }
    sort(&mut roots);
    roots
}

fn color(node: &mut Node, root: usize) {
    node.root = root;
    for child in &mut node.children {
        color(child, root);
    }
}

fn sort(nodes: &mut Vec<Node>) {
    nodes.retain(|node| node.value > 0.0);
    nodes.sort_by(|a, b| b.value.total_cmp(&a.value));
    for node in nodes {
        sort(&mut node.children);
    }
}

/// Divides a rectangle by `values`, largest first, into pieces as near to
/// squares as they come (Bruls, Huizing and van Wijk's squarified treemap).
fn squarified(values: &[f64], mut room: Rect) -> Vec<Rect> {
    let mut left: f64 = values.iter().sum();
    let mut made = Vec::with_capacity(values.len());
    let mut start = 0;
    while start < values.len() && left > 0.0 {
        let area = f64::from(room.width) * f64::from(room.height);
        let side = f64::from(room.width.min(room.height)).max(1e-6);
        let scale = area / left;
        // The worst shape in a row of so many pieces.
        let worst = |row: &[f64]| {
            let sum: f64 = row.iter().sum::<f64>() * scale;
            let deep = sum / side;
            row.iter()
                .map(|value| {
                    let long = value * scale / deep;
                    (long / deep).max(deep / long)
                })
                .fold(0.0, f64::max)
        };
        let mut end = start + 1;
        while end < values.len() && worst(&values[start..=end]) <= worst(&values[start..end]) {
            end += 1;
        }
        let sum: f64 = values[start..end].iter().sum();
        let down = room.width >= room.height;
        let deep = (sum / left) as f32 * if down { room.width } else { room.height };
        let mut along = if down { room.y } else { room.x };
        for value in &values[start..end] {
            let share = (value / sum) as f32;
            let rect = if down {
                Rect::new(room.x, along, deep, room.height * share)
            } else {
                Rect::new(along, room.y, room.width * share, deep)
            };
            along += if down { rect.height } else { rect.width };
            made.push(rect);
        }
        if down {
            room = Rect::new(
                room.x + deep,
                room.y,
                (room.width - deep).max(0.0),
                room.height,
            );
        } else {
            room = Rect::new(
                room.x,
                room.y + deep,
                room.width,
                (room.height - deep).max(0.0),
            );
        }
        left -= sum;
        start = end;
    }
    made
}

/// How a node is filled: as its own point says, or as its branch does.
fn paint(layout: &Layout, series: &Series, node: &Node) -> (Fill, Option<Outline>) {
    let own = series
        .points
        .get(&(node.point as u32))
        .map(|point| &point.look);
    let fill = own.and_then(|look| look.fill.clone());
    let fill = fill
        .or_else(|| series.look.fill.clone())
        .unwrap_or_else(|| look::series_color(layout.chart, node.root).into());
    let line = own
        .and_then(|look| look.line.clone())
        .or_else(|| series.look.line.clone())
        .unwrap_or_else(|| Outline::new(Color::theme(ThemeSlot::Light1), 3 * look::POINT / 4));
    (fill, look::visible(line))
}

/// Black or white on a node.
fn ink_on(layout: &Layout, fill: &Fill) -> Color {
    let palette = layout.env.palette;
    let behind = match fill {
        Fill::Solid(color) => color.resolve(palette),
        _ => Rgba::WHITE,
    };
    crate::labels::readable(palette, behind)
}

/// What is written on a node.
fn says(layout: &Layout, series: &Series, look: &LabelLook, node: &Node) -> String {
    let mut said = Vec::new();
    if look.series {
        said.push(layout.series_name(&series.name.text, series.id as usize));
    }
    if look.category {
        said.push(node.name.clone());
    }
    if look.value {
        let code = look.format.as_deref().unwrap_or(&series.values.format);
        said.push(layout.env.numerals.format(node.value, code));
    }
    said.join(look.separator.as_deref().unwrap_or(", "))
}

fn hand_on(layout: &Layout, look: &LabelLook, fill: &Fill, grown: f32) -> Hand {
    // The chart's own text colour may well not be read on a fill.
    let text = TextLook {
        color: look.text.color,
        size: look
            .text
            .size
            .or(layout.chart.text.size)
            .map(|size| size * grown),
        ..look.text.over(&layout.chart.text)
    };
    let fonts = (layout.env.family, layout.env.east_asian);
    Hand::new(&text, fonts, 10.0, ink_on(layout, fill))
}

pub(super) fn draw_treemap(
    layout: &Layout,
    drawing: &mut Drawing,
    parents: ParentLabels,
    plot: Rect,
) {
    let group: &Group = drawing.group;
    let Some(series) = group.series.first() else {
        return;
    };
    let roots = tree(series);
    let labels = series.labels.as_ref().or(group.labels.as_ref());
    let look = labels.map(|labels| &labels.look);
    let fonts = layout.env.fonts;
    let values: Vec<f64> = roots.iter().map(|root| root.value).collect();
    let part_of = |node: &Node| {
        Part::Point(
            crate::picture::SeriesAt {
                group: drawing.index,
                series: 0,
            },
            node.point,
        )
    };
    let mut text: Vec<Mark> = Vec::new();
    let mut shapes: Vec<(Part, Rect, Fill, Option<Outline>)> = Vec::new();
    for (root, mut rect) in roots.iter().zip(squarified(&values, plot)) {
        // A little of the page between branches.
        let (fill, line) = paint(layout, series, root);
        rect = rect.grow(-1.0);
        if rect.width <= 0.0 || rect.height <= 0.0 {
            continue;
        }
        let is_leaf = root.children.is_empty();
        let mut inner = rect;
        let mut head = 0.0;
        if let (Some(look), false) = (look, is_leaf || parents == ParentLabels::None) {
            let hand = hand_on(layout, look, &fill, 1.15);
            let name = crate::text::shortened(&root.name, &hand.font, rect.width - 8.0, fonts);
            let block = Block::of(&name, &hand, f32::INFINITY, fonts);
            let tall = block.height + 5.0;
            if tall < rect.height * 0.6 && block.width < rect.width - 6.0 {
                head = tall;
                if parents == ParentLabels::Banner {
                    let strip = Rect::new(rect.x, rect.y, rect.width, tall);
                    shapes.push((part_of(root), strip, fill.clone(), line.clone()));
                    inner = Rect::new(rect.x, rect.y + tall, rect.width, rect.height - tall);
                }
                block.place_at(
                    part_of(root),
                    rect.x + 5.0,
                    rect.y + 3.0,
                    Flush::Left,
                    &mut text,
                );
            }
        }
        let head = if parents == ParentLabels::Banner {
            0.0
        } else {
            head
        };
        leaves(root, inner, &mut |node, rect| {
            let (fill, line) = paint(layout, series, node);
            if let Some(look) = look {
                // At the foot of each piece, clear of the branch's name.
                let hand = hand_on(layout, look, &fill, 1.0);
                let said = says(layout, series, look, node);
                let room = rect.width - 8.0;
                let block = Block::of(&said, &hand, room, fonts);
                let under_name = rect.y < inner.y + 1.0 && rect.x < inner.x + rect.width;
                let clear = if under_name { head } else { 0.0 };
                if block.fits(room) && block.height + 5.0 + clear <= rect.height {
                    let top = rect.bottom() - block.height - 3.0;
                    block.place_at(part_of(node), rect.x + 5.0, top, Flush::Left, &mut text);
                }
            }
            shapes.push((part_of(node), rect, fill, line));
        });
    }
    for (part, rect, fill, line) in shapes {
        drawing.shape(
            part,
            Path::rect(rect),
            fill,
            line,
            series.look.effects.clone(),
        );
    }
    drawing.marks.append(&mut text);
}

/// Every leaf of a node in its share of a rectangle.
fn leaves(node: &Node, room: Rect, each: &mut dyn FnMut(&Node, Rect)) {
    if node.children.is_empty() {
        each(node, room);
        return;
    }
    let values: Vec<f64> = node.children.iter().map(|child| child.value).collect();
    for (child, rect) in node.children.iter().zip(squarified(&values, room)) {
        leaves(child, rect, each);
    }
}

pub(super) fn draw_sunburst(layout: &Layout, drawing: &mut Drawing, plot: Rect) {
    let group: &Group = drawing.group;
    let Some(series) = group.series.first() else {
        return;
    };
    let roots = tree(series);
    let depth = roots.iter().map(depth_of).max().unwrap_or(0);
    if depth == 0 {
        return;
    }
    let radius = plot.width.min(plot.height) / 2.0;
    // The hole is as wide as a ring.
    let ring = radius / (depth as f32 + 1.0);
    let whole: f64 = roots.iter().map(|root| root.value).sum();
    let mut slices = Vec::new();
    around(&roots, 0, 0.0, 360.0 / whole, &mut slices);
    let labels = series.labels.as_ref().or(group.labels.as_ref());
    let (cx, cy) = plot.center();
    let mut text: Vec<Mark> = Vec::new();
    for (node, level, from, sweep) in slices {
        let inner = ring * (level as f32 + 1.0);
        let outer = inner + ring;
        let (fill, line) = paint(layout, series, node);
        let part = Part::Point(drawing.at(0), node.point);
        if let Some(labels) = labels {
            let look = &labels.look;
            let hand = hand_on(layout, look, &fill, 1.0);
            let said = says(layout, series, look, node);
            let block = Block::of(&said, &hand, f32::INFINITY, layout.env.fonts);
            // Along the ring where the piece is wide enough for it, or else
            // outwards.
            let middle = (inner + outer) / 2.0;
            let long = sweep.to_radians() * inner;
            let gap = line.as_ref().map_or(0.0, |line| points(line.width)) + 3.0;
            let angle = from + sweep / 2.0;
            let level_with =
                block.width + gap <= long.min(middle * 1.2) && block.height + gap <= ring * 0.9;
            let outwards = block.width + gap <= ring && block.height + gap / 2.0 <= long;
            let turned = if level_with {
                // Upside down below the middle, unless it is turned round.
                Some(if (90.0..270.0).contains(&angle) {
                    angle + 180.0
                } else {
                    angle
                })
            } else if outwards {
                Some(if angle < 180.0 {
                    angle - 90.0
                } else {
                    angle + 90.0
                })
            } else {
                None
            };
            if let Some(turned) = turned {
                let (sin, cos) = (angle - 90.0).to_radians().sin_cos();
                let at = (cx + cos * middle, cy + sin * middle);
                block.place(part, at, turned, Flush::Center, &mut text);
            }
        }
        let path = Path::ring_slice(cx, cy, inner, outer, from - 90.0, sweep);
        drawing.shape(part, path, fill, line, series.look.effects.clone());
    }
    drawing.marks.append(&mut text);
}

fn depth_of(node: &Node) -> usize {
    1 + node.children.iter().map(depth_of).max().unwrap_or(0)
}

/// Every node with its ring and its angles, from the top clockwise.
fn around<'a>(
    nodes: &'a [Node],
    level: usize,
    mut from: f32,
    scale: f64,
    slices: &mut Vec<(&'a Node, usize, f32, f32)>,
) {
    for node in nodes {
        let sweep = (node.value * scale) as f32;
        slices.push((node, level, from, sweep));
        around(&node.children, level + 1, from, scale, slices);
        from += sweep;
    }
}

/// The names and colours a treemap's or sunburst's legend shows: its
/// branches.
pub(crate) fn branches(layout: &Layout, series: &Series) -> Vec<(String, Fill, Option<Outline>)> {
    let mut roots = tree(series);
    roots.sort_by_key(|root| root.root);
    roots
        .into_iter()
        .map(|root| {
            let (fill, line) = paint(layout, series, &root);
            (root.name, fill, line)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::{ChartKind, Table};
    use crate::layout::Phrases;

    #[test]
    fn a_tree_grows_from_cells_left_empty_under_a_name() {
        let table = Table::sample(ChartKind::Treemap, &Phrases::chinese());
        let series = Series {
            categories: table.categories,
            values: table.series[0].1.clone(),
            ..Series::default()
        };
        let roots = tree(&series);
        let names: Vec<&str> = roots.iter().map(|root| root.name.as_str()).collect();
        assert_eq!(names, ["华东", "华北", "华南"]);
        assert_eq!(roots[0].value, 79.0);
        assert_eq!(roots[0].children.len(), 3);
        assert_eq!(roots[0].children[1].children.len(), 2);
        assert_eq!(depth_of(&roots[0]), 3);
    }

    #[test]
    fn pieces_fill_the_room_by_their_values() {
        let values = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let room = Rect::new(10.0, 10.0, 60.0, 40.0);
        let made = squarified(&values, room);
        for (value, rect) in values.iter().zip(&made) {
            assert!((f64::from(rect.width * rect.height) - value * 100.0).abs() < 0.1);
            let shape = rect.width.max(rect.height) / rect.width.min(rect.height);
            assert!(shape < 3.1, "{rect:?}");
        }
        assert_eq!(made.len(), 7);
    }
}
