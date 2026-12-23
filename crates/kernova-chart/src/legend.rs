//! The legend.

use crate::axes::Rulers;
use crate::layout::{GAP, Layout, is_flat, push_look, push_shape};
use crate::look;
use crate::model::{Categories, Grouping, Kind, Legend, LegendSide, Trend};
use crate::picture::{Mark, Part};
use crate::plot;
use crate::solid;
use crate::text::{Block, Flush};
use kernova_drawing::style::{Effects, Fill, Outline};
use kernova_drawing::{Path, Rect};

/// What stands for a series: a patch of its fill, or a piece of its line
/// with a marker.
#[derive(Clone)]
pub(crate) enum Key {
    Patch(Fill, Option<Outline>),
    Line(Option<Outline>, Option<(Path, Fill, Option<Outline>)>),
}

pub(crate) struct Entry {
    pub part: Part,
    pub name: String,
    pub key: Key,
}

/// How wide a key is against its text's size.
pub(crate) fn key_width(key: &Key, size: f32) -> f32 {
    match key {
        Key::Patch(..) => size * 0.65,
        Key::Line(..) => size * 2.1,
    }
}

impl Key {
    /// Draws the key with its left end's middle at `(x, y)`.
    pub fn draw(self, part: Part, x: f32, y: f32, size: f32, marks: &mut Vec<Mark>) {
        let width = key_width(&self, size);
        match self {
            Key::Patch(fill, line) => {
                let patch = Path::rect(Rect::new(x, y - width / 2.0, width, width));
                push_shape(marks, part, patch, fill, line, Effects::default());
            }
            Key::Line(line, marker) => {
                let path = Path::polyline(&[(x, y), (x + width, y)]);
                // Its arrowheads belong to the line, not to its key.
                let line = line.map(|line| Outline {
                    head: Default::default(),
                    tail: Default::default(),
                    ..line
                });
                push_shape(marks, part, path, Fill::None, line, Effects::default());
                if let Some((path, fill, line)) = marker {
                    let place = kernova_drawing::Affine::translate(x + width / 2.0, y);
                    let path = path.transformed(place);
                    push_shape(marks, part, path, fill, line, Effects::default());
                }
            }
        }
    }
}

/// The key of a series, or of one of its points.
pub(crate) fn key_of(
    layout: &Layout,
    group: &crate::model::Group,
    s: usize,
    point: Option<usize>,
) -> Key {
    let series = &group.series[s];
    if look::is_linear(&group.kind) {
        let marker = look::marker(layout.chart, group, series, 0).map(|mark| {
            let path = plot::symbol(mark.symbol, 0.0, 0.0, mark.size.min(10.0) / 2.0);
            (path, mark.fill, mark.line)
        });
        Key::Line(look::line(layout.chart, group, series, point), marker)
    } else {
        let (fill, line, _) = look::body(layout.chart, group, series, point, false);
        Key::Patch(fill, line)
    }
}

/// The legend's entries, in the order they are read.
pub(crate) fn entries(layout: &Layout, rulers: &Rulers, wanted: &Legend) -> Vec<Entry> {
    let chart = layout.chart;
    let mut entries: Vec<Vec<Entry>> = Vec::new();
    let mut trends = Vec::new();
    let mut number = 0;
    for (g, group) in chart.groups.iter().enumerate() {
        let by_point =
            look::varies(group) || matches!(group.kind, Kind::Pie(_) | Kind::PieOfPie(_));
        let mut own = Vec::new();
        // Some kinds name what their colours stand for.
        let named: Option<Vec<(String, Key)>> = match (&group.kind, group.series.first()) {
            (Kind::Waterfall { .. }, Some(series)) => {
                let phrases = &layout.env.phrases;
                let steps = [
                    (&phrases.increase, plot::Step::Up),
                    (&phrases.decrease, plot::Step::Down),
                    (&phrases.total, plot::Step::Total),
                ];
                Some(
                    steps
                        .into_iter()
                        .map(|(name, step)| {
                            let (fill, line) = plot::step_look(layout, series, step);
                            (name.clone(), Key::Patch(fill, line))
                        })
                        .collect(),
                )
            }
            (Kind::Treemap { .. } | Kind::Sunburst, Some(series)) => Some(
                plot::branches(layout, series)
                    .into_iter()
                    .map(|(name, fill, line)| (name, Key::Patch(fill, line)))
                    .collect(),
            ),
            (Kind::Surface(surface), _) => Some(solid::band_keys(layout, rulers, group, surface)),
            _ => None,
        };
        if let Some(named) = named {
            for (name, key) in named {
                own.push(Entry {
                    part: Part::LegendEntry(number),
                    name,
                    key,
                });
                number += 1;
            }
        } else if by_point {
            // Its points, named by their categories.
            let Some(series) = group.series.first() else {
                continue;
            };
            let count = series.values.values.len().max(series.categories.len());
            for i in 0..count {
                let name = match &series.categories {
                    Categories::Names { levels, .. } => levels
                        .first()
                        .and_then(|level| level.get(i).cloned().flatten())
                        .unwrap_or_else(|| (i + 1).to_string()),
                    Categories::Numbers(numbers) => numbers.get(i).map_or(String::new(), |value| {
                        layout.env.numerals.format(value, &numbers.format)
                    }),
                };
                own.push(Entry {
                    part: Part::LegendEntry(number),
                    name,
                    key: key_of(layout, group, 0, Some(i)),
                });
                number += 1;
            }
        } else {
            for (s, series) in group.series.iter().enumerate() {
                own.push(Entry {
                    part: Part::LegendEntry(number),
                    name: layout.series_name(&series.name.text, series.id as usize),
                    key: key_of(layout, group, s, None),
                });
                number += 1;
                for trend in &series.trendlines {
                    let name = trend.name.clone().unwrap_or_else(|| {
                        let phrases = &layout.env.phrases;
                        let of = layout.series_name(&series.name.text, series.id as usize);
                        let phrase = match trend.trend {
                            Trend::Linear => &phrases.linear,
                            Trend::Exponential => &phrases.exponential,
                            Trend::Logarithmic => &phrases.logarithmic,
                            Trend::Polynomial(_) => &phrases.polynomial,
                            Trend::Power => &phrases.power,
                            Trend::MovingAverage(period) => {
                                let count = period.to_string();
                                return phrases
                                    .moving_average
                                    .replacen("{}", &count, 1)
                                    .replacen("{}", &of, 1);
                            }
                        };
                        phrase.replacen("{}", &of, 1)
                    });
                    let line = plot::trend_line(layout, group, series, trend);
                    trends.push((g, name, Key::Line(line, None)));
                }
            }
        }
        // Beside the plot, entries stand as the bars do: the top of a stack
        // first.
        let upwards = match &group.kind {
            Kind::Bar(bars) => (bars.grouping == Grouping::Standard) == bars.sideways,
            Kind::Area(areas) => areas.grouping != Grouping::Standard,
            Kind::Surface(_) => true,
            _ => false,
        };
        if upwards && !is_flat(wanted.side) {
            own.reverse();
        }
        entries.push(own);
    }
    let mut entries: Vec<Entry> = entries.into_iter().flatten().collect();
    for (_, name, key) in trends {
        entries.push(Entry {
            part: Part::LegendEntry(number),
            name,
            key,
        });
        number += 1;
    }
    entries.retain(|entry| match entry.part {
        Part::LegendEntry(at) => !wanted.hidden.contains(&(at as u32)),
        _ => true,
    });
    entries
}

/// Lays the legend out on its side of `room` and takes its room away.
/// Draws the legend, and says where it is.
pub(crate) fn place(
    layout: &Layout,
    wanted: &Legend,
    entries: Vec<Entry>,
    room: &mut Rect,
    marks: &mut Vec<Mark>,
) -> Option<Rect> {
    if entries.is_empty() {
        return None;
    }
    let hand = layout.hand(&wanted.text);
    let size = hand.font.size;
    let flat = is_flat(wanted.side);
    let by_hand = wanted
        .place
        .filter(|place| place.width.is_some() && place.height.is_some());
    let most = match by_hand {
        Some(place) => place.width.unwrap_or(1.0) * layout.width,
        None if flat => room.width,
        None => room.width * 0.36,
    };
    const KEY_GAP: f32 = 4.0;
    let apart = size * 1.3;
    let widest_key = entries
        .iter()
        .map(|entry| key_width(&entry.key, size))
        .fold(0.0, f32::max);
    let room_for_name = (most - widest_key - KEY_GAP).max(size);
    let items: Vec<(Part, Key, Block)> = entries
        .into_iter()
        .map(|entry| {
            let block = Block::of(&entry.name, &hand, room_for_name, layout.env.fonts);
            (entry.part, entry.key, block)
        })
        .collect();
    let line = layout.env.fonts.measure("0", &hand.font).height();
    let wide = |(_, _, block): &(Part, Key, Block)| widest_key + KEY_GAP + block.width;
    let widest = items.iter().map(wide).fold(0.0, f32::max);
    let alone = |(_, key, block): &(Part, Key, Block)| key_width(key, size) + KEY_GAP + block.width;
    let one_row: f32 = items.iter().map(alone).sum::<f32>() + apart * (items.len() - 1) as f32;

    // In one row where they fit; or else in columns under each other.
    let wants_rows = flat || by_hand.is_some_and(|_| most > widest * 2.0);
    let columns = if !wants_rows {
        1
    } else if one_row <= most {
        items.len()
    } else {
        (((most + apart) / (widest + apart)).floor() as usize).max(1)
    };
    let row_gap = if flat { 2.0 } else { size * 0.45 };
    let row_high = items
        .iter()
        .map(|(_, _, block)| block.height)
        .fold(line, f32::max);
    let limit = by_hand.map_or(
        if flat {
            layout.height * 0.4
        } else {
            room.height
        },
        |place| place.height.unwrap_or(1.0) * layout.height,
    );
    let fit = (((limit + row_gap) / (row_high + row_gap)).floor() as usize).max(1);
    // Too many for one column beside the plot: a second, if it is narrow.
    let rows = items.len().div_ceil(columns);
    let columns = if !wants_rows && rows > fit {
        items
            .len()
            .div_ceil(fit)
            .min(((most / (widest + apart)).floor() as usize).max(1))
    } else {
        columns
    };
    let rows = items.len().div_ceil(columns).min(fit);
    let single = columns >= items.len();
    let width = if single {
        one_row
    } else {
        widest * columns as f32 + apart * (columns - 1) as f32
    };
    let height = row_high * rows as f32 + row_gap * (rows - 1) as f32;

    let own = match wanted.side {
        LegendSide::Bottom => Rect::new(
            room.x + (room.width - width) / 2.0,
            room.bottom() - height,
            width,
            height,
        ),
        LegendSide::Top => Rect::new(room.x + (room.width - width) / 2.0, room.y, width, height),
        LegendSide::Right => Rect::new(
            room.right() - width,
            room.y + (room.height - height) / 2.0,
            width,
            height,
        ),
        LegendSide::TopRight => Rect::new(room.right() - width, room.y, width, height),
        LegendSide::Left => Rect::new(room.x, room.y + (room.height - height) / 2.0, width, height),
    };
    let at = match wanted.place {
        Some(place) => {
            let set = layout.set_place(Some(place), own);
            // In the middle of a box larger than it needs.
            Rect::new(
                set.x + ((set.width - width) / 2.0).max(0.0),
                set.y + ((set.height - height) / 2.0).max(0.0),
                width,
                height,
            )
        }
        None => own,
    };
    push_look(marks, Part::Legend, at.grow(3.0), &wanted.look);
    let mut left = at.x;
    for (i, (part, key, block)) in items.into_iter().enumerate() {
        let (row, column) = (i / columns, i % columns);
        if row >= rows {
            break;
        }
        let x = if single {
            left
        } else {
            at.x + column as f32 * (widest + apart)
        };
        // Side by side, each name is next to its own key; under each other,
        // the names are flush.
        let own = key_width(&key, size);
        let room = if single { own } else { widest_key };
        left += room + KEY_GAP + block.width + apart;
        let y = at.y + row as f32 * (row_high + row_gap) + row_high / 2.0;
        // The key beside the first line of a long name.
        let first = y - block.height / 2.0 + block.height / block.line_count().max(1) as f32 / 2.0;
        key.draw(part, x + (room - own) / 2.0, first, size, marks);
        let top = y - block.height / 2.0;
        block.place_at(part, x + room + KEY_GAP, top, Flush::Left, marks);
    }
    if wanted.overlay
        || wanted
            .place
            .is_some_and(|place| !place.moved && place.x.is_some())
    {
        return Some(at);
    }
    let gap = GAP + 2.0;
    match wanted.side {
        LegendSide::Bottom => room.height -= (height + gap).min(room.height * 0.6),
        LegendSide::Top => {
            let taken = (height + gap).min(room.height * 0.6);
            room.y += taken;
            room.height -= taken;
        }
        LegendSide::Right | LegendSide::TopRight => {
            room.width -= (width + gap * 1.5).min(room.width * 0.6);
        }
        LegendSide::Left => {
            let taken = (width + gap * 1.5).min(room.width * 0.6);
            room.x += taken;
            room.width -= taken;
        }
    }
    Some(at)
}
