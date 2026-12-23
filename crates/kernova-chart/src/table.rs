//! The table of the data under a chart.

use crate::layout::{Layout, push_look, push_shape};
use crate::legend::{Key, key_of, key_width};
use crate::look;
use crate::model::DataTable;
use crate::picture::{Mark, Part};
use crate::text::{Block, Flush, shortened};
use kernova_drawing::style::{Effects, Fill};
use kernova_drawing::{Path, Rect};
use std::borrow::Cow;

/// Draws the table with its columns under the plot's categories, from `top`
/// down. `centers` are the columns' middles, `names` what is over them.
/// Returns the box it takes.
pub(crate) fn draw(
    layout: &Layout,
    wanted: &DataTable,
    plot: Rect,
    top: f32,
    names: &[Cow<'_, str>],
    centers: &[f32],
    marks: &mut Vec<Mark>,
) -> Rect {
    let part = Part::DataTable;
    let fonts = layout.env.fonts;
    let hand = layout.hand(&wanted.text);
    let size = hand.font.size;
    let line = fonts.measure("0", &hand.font).height();
    let row = line + 3.0;
    let column = plot.width / centers.len().max(1) as f32;
    let room = (column - 3.0).max(1.0);

    // A row to each series: its key, its name, its values.
    let mut rows: Vec<(Key, String, Vec<String>)> = Vec::new();
    for group in &layout.chart.groups {
        for (s, series) in group.series.iter().enumerate() {
            let values = (0..centers.len())
                .map(|i| match series.values.get(i) {
                    Some(value) => layout.env.numerals.format(value, &series.values.format),
                    None => String::new(),
                })
                .collect();
            rows.push((
                key_of(layout, group, s, None),
                layout.series_name(&series.name.text, series.id as usize),
                values,
            ));
        }
    }
    let key_room = if wanted.keys {
        let keys = rows.iter().map(|(key, ..)| key_width(key, size));
        keys.fold(0.0, f32::max) + 7.0
    } else {
        4.0
    };
    let widest = rows
        .iter()
        .map(|(_, name, _)| fonts.measure(name, &hand.font).width)
        .fold(0.0, f32::max)
        .min(layout.width * 0.22);
    let left = plot.x - key_room - widest - 4.0;

    // Text comes after the lines, and first says how high its row is.
    let mut text = Vec::new();
    let heads: Vec<Block> = names
        .iter()
        .map(|name| Block::of(name, &hand, room, fonts))
        .collect();
    let head = heads
        .iter()
        .map(|block| block.height)
        .fold(line, f32::max)
        .min(line * 3.0)
        + 3.0;
    for (block, center) in heads.into_iter().zip(centers) {
        block.place(
            part,
            (*center, top + head / 2.0),
            0.0,
            Flush::Center,
            &mut text,
        );
    }
    let mut y = top + head;
    let mut edges = vec![top, y];
    for (key, name, values) in rows {
        let middle = y + row / 2.0;
        if wanted.keys {
            key.draw(part, left + 3.0, middle, size, &mut text);
        }
        let name = shortened(&name, &hand.font, widest, fonts);
        let block = Block::of(&name, &hand, f32::INFINITY, fonts);
        let x = left + key_room;
        block.place_at(part, x, middle - line / 2.0, Flush::Left, &mut text);
        for (value, center) in values.iter().zip(centers) {
            let value = shortened(value, &hand.font, room, fonts);
            let block = Block::of(&value, &hand, f32::INFINITY, fonts);
            block.place(part, (*center, middle), 0.0, Flush::Center, &mut text);
        }
        y += row;
        edges.push(y);
    }
    let at = Rect::new(left, top, plot.right() - left, y - top);
    push_look(marks, part, at, &wanted.look);

    let mut path = Path::new();
    if wanted.horizontal {
        for (i, edge) in edges.iter().enumerate() {
            let last = i + 1 == edges.len();
            if i > 0 && (!last || wanted.outline) {
                path.move_to(left, *edge).line_to(plot.right(), *edge);
            }
        }
    }
    if wanted.vertical {
        for i in 1..centers.len() {
            let x = plot.x + column * i as f32;
            path.move_to(x, top).line_to(x, y);
        }
    }
    if wanted.outline {
        path.move_to(left, top + head).line_to(left, y);
        path.move_to(plot.x, top).line_to(plot.x, y);
        path.move_to(plot.right(), top).line_to(plot.right(), y);
        if !wanted.horizontal {
            path.move_to(left, y).line_to(plot.right(), y);
            path.move_to(left, top + head).line_to(plot.x, top + head);
        }
    }
    let rule = look::rule(&wanted.look, 0.15);
    push_shape(marks, part, path, Fill::None, rule, Effects::default());
    marks.append(&mut text);
    at
}
