//! How the parts of a chart look that do not say so themselves.

use crate::model::{Chart, Group, Kind, Look, Marker, Series, Symbol, no_line, soft_text};
use kernova_drawing::style::{Cap, Effects, Fill, Join, Outline};
use kernova_drawing::{Color, ThemeSlot};

/// One point's width of a line, in EMU.
pub const POINT: i64 = 12_700;

/// What Office's colour lists change the accents by, once each has been
/// used: lighter and darker in turn.
const VARIATIONS: [(f32, f32); 9] = [
    (1.0, 0.0),
    (0.6, 0.0),
    (0.8, 0.2),
    (0.8, 0.0),
    (0.6, 0.4),
    (0.5, 0.0),
    (0.7, 0.3),
    (0.7, 0.0),
    (0.5, 0.5),
];

/// The `index`th colour series take in turn.
pub fn series_color(chart: &Chart, index: usize) -> Color {
    let accents = ThemeSlot::ACCENTS.map(Color::theme);
    let colors = if chart.colors.is_empty() {
        &accents[..]
    } else {
        &chart.colors[..]
    };
    let (lum_mod, lum_off) = VARIATIONS[index / colors.len() % VARIATIONS.len()];
    let color = colors[index % colors.len()];
    if lum_mod == 1.0 {
        color
    } else {
        color.lum(color.lum_mod * lum_mod, color.lum_off * lum_mod + lum_off)
    }
}

/// Whether a kind of chart is drawn as lines rather than filled shapes.
pub fn is_linear(kind: &Kind) -> bool {
    match kind {
        Kind::Line(lines) => !lines.deep,
        Kind::Scatter => true,
        Kind::Radar { filled } => !filled,
        _ => false,
    }
}

/// Whether each point of a series has a colour of its own.
pub fn varies(group: &Group) -> bool {
    match group.kind {
        Kind::Pie(_) | Kind::PieOfPie(_) => group.vary_colors,
        Kind::Treemap { .. } | Kind::Sunburst => true,
        _ => group.vary_colors && group.series.len() == 1,
    }
}

/// The colour a series, or one point of it, takes by itself.
pub fn own_color(chart: &Chart, group: &Group, series: &Series, point: Option<usize>) -> Color {
    let index = match point {
        Some(point) if varies(group) => point,
        _ => series.id as usize,
    };
    series_color(chart, index)
}

/// Looks laid over each other, the first that says something counting.
fn first<T: Clone>(looks: &[Option<&Look>], part: impl Fn(&Look) -> Option<T>) -> Option<T> {
    looks.iter().flatten().find_map(|look| part(look))
}

/// The fill, line and effects of a bar, slice, area or bubble: a series, or
/// one of its points; `below` for one below zero.
pub fn body(
    chart: &Chart,
    group: &Group,
    series: &Series,
    point: Option<usize>,
    below: bool,
) -> (Fill, Option<Outline>, Effects) {
    let at_point = point
        .and_then(|point| series.points.get(&(point as u32)))
        .map(|point| &point.look);
    let looks = [at_point, Some(&series.look)];
    let fill = match (below, series.inverted) {
        (true, Some(color)) => Some(Fill::Solid(color)),
        _ => first(&looks, |look| look.fill.clone()),
    };
    let fill = fill.unwrap_or_else(|| own_color(chart, group, series, point).into());
    let line = first(&looks, |look| look.line.clone()).unwrap_or_else(no_line);
    let effects = match at_point {
        Some(look) if !look.effects.is_none() => look.effects.clone(),
        _ => series.look.effects.clone(),
    };
    (fill, visible(line), effects)
}

/// A line that is drawn, if it is.
pub fn visible(line: Outline) -> Option<Outline> {
    (!matches!(line.ink, Fill::None)).then_some(line)
}

/// The line of a line, scatter or radar series, or of the piece of it that
/// ends at a point.
pub fn line(
    chart: &Chart,
    group: &Group,
    series: &Series,
    point: Option<usize>,
) -> Option<Outline> {
    let at_point = point
        .and_then(|point| series.points.get(&(point as u32)))
        .map(|point| &point.look);
    let line = first(&[at_point, Some(&series.look)], |look| look.line.clone());
    visible(line.unwrap_or_else(|| Outline {
        cap: Cap::Round,
        join: Join::Round,
        ..Outline::new(own_color(chart, group, series, None), 9 * POINT / 4)
    }))
}

/// A marker with everything said.
pub struct Mark {
    pub symbol: Symbol,
    pub size: f32,
    pub fill: Fill,
    pub line: Option<Outline>,
    pub effects: Effects,
}

/// The marker of a point; `None` where there is none.
pub fn marker(chart: &Chart, group: &Group, series: &Series, point: usize) -> Option<Mark> {
    let own = series
        .points
        .get(&(point as u32))
        .and_then(|point| point.marker.as_ref());
    let markers: [Option<&Marker>; 2] = [own, Some(&series.marker)];
    let find =
        |part: &dyn Fn(&Marker) -> Option<Symbol>| markers.iter().flatten().find_map(|m| part(m));
    let symbol = find(&|marker| marker.symbol)
        .unwrap_or(Symbol::AUTO[series.id as usize % Symbol::AUTO.len()]);
    if symbol == Symbol::None {
        return None;
    }
    let size = markers
        .iter()
        .flatten()
        .find_map(|marker| marker.size)
        .unwrap_or(5.0)
        .clamp(2.0, 72.0);
    let looks = markers.map(|marker| marker.map(|marker| &marker.look));
    let color = own_color(chart, group, series, Some(point));
    // Symbols of lines only have nothing to fill.
    let open = matches!(symbol, Symbol::X | Symbol::Plus | Symbol::Star);
    let fill = if open {
        Fill::None
    } else {
        first(&looks, |look| look.fill.clone()).unwrap_or_else(|| color.into())
    };
    let line = first(&looks, |look| look.line.clone())
        .unwrap_or_else(|| Outline::new(color, 3 * POINT / 4));
    Some(Mark {
        symbol,
        size,
        fill,
        line: visible(line),
        effects: looks[1]
            .map(|look| look.effects.clone())
            .unwrap_or_default(),
    })
}

/// A thin line in the text's colour, `share` as strong, unless `look` says
/// another.
pub fn rule(look: &Look, share: f32) -> Option<Outline> {
    visible(
        look.line
            .clone()
            .unwrap_or_else(|| Outline::new(soft_text(share), 3 * POINT / 4)),
    )
}
