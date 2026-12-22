//! Backgrounds of slides, layouts and masters: `p:bg`.

use super::theme::ColorContext;
use super::{Tools, Warning};
use crate::package::Relationships;
use crate::units::{parse_number, percentage};
use crate::xml::Element;
use kernova_slides::{Background, BackgroundPicture, Gradient, GradientStop, MAX_GRADIENT_STOPS};

/// Whether two backgrounds look the same. A colour of the theme is another
/// one than the fixed colour it is.
pub(crate) fn looks_alike(a: &Background, b: &Background) -> bool {
    match (a, b) {
        (Background::Solid(a), Background::Solid(b)) => a.fixed() == b.fixed(),
        (a, b) => a == b,
    }
}

/// The background a slide, layout or master sets itself; `None` leaves it
/// to what it takes after. `rels` are its part's relationships.
pub(crate) fn own(
    root: &Element,
    colors: &ColorContext<'_>,
    rels: &Relationships,
    tools: &mut Tools<'_>,
) -> Option<Background> {
    let bg = root.child("p:cSld")?.child("p:bg")?;
    if let Some(props) = bg.child("p:bgPr") {
        return fill(props.elements(), colors, rels, tools);
    }
    // One of the theme's fills, in a colour given here.
    let reference = bg.child("p:bgRef")?;
    let color = colors.resolve_in(reference);
    let index = reference.attr("idx").and_then(parse_number).unwrap_or(0.0);
    let theme = colors.theme;
    let styled = theme
        .background_fill(index.clamp(0.0, 9999.0) as usize)
        .and_then(|element| {
            let colors = ColorContext {
                placeholder: color,
                ..*colors
            };
            fill(std::iter::once(element), &colors, &theme.rels, tools)
        });
    styled.or(color.map(Background::Solid))
}

/// The background the first fill among `elements` gives.
fn fill<'e>(
    elements: impl Iterator<Item = &'e Element>,
    colors: &ColorContext<'_>,
    rels: &Relationships,
    tools: &mut Tools<'_>,
) -> Option<Background> {
    for element in elements {
        match element.name.as_str() {
            "a:solidFill" => return colors.resolve_in(element).map(Background::Solid),
            "a:gradFill" => {
                let gradient = gradient(element, colors, tools)?;
                return Some(Background::Gradient(gradient));
            }
            "a:blipFill" => return picture(element, rels, tools),
            "a:pattFill" => {
                tools.warnings.add(Warning::Backgrounds);
                let color = |name: &str| colors.resolve_in(element.child(name)?);
                return color("a:bgClr")
                    .or_else(|| color("a:fgClr"))
                    .map(Background::Solid);
            }
            _ => {}
        }
    }
    None
}

fn gradient(
    element: &Element,
    colors: &ColorContext<'_>,
    tools: &mut Tools<'_>,
) -> Option<Gradient> {
    let mut stops: Vec<GradientStop> = element
        .child("a:gsLst")?
        .children_named("a:gs")
        .filter_map(|stop| {
            Some(GradientStop {
                position: stop
                    .attr("pos")
                    .and_then(percentage)
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0) as f32,
                color: colors.resolve_in(stop)?,
            })
        })
        .collect();
    stops.sort_by(|a, b| a.position.total_cmp(&b.position));
    if stops.len() > MAX_GRADIENT_STOPS {
        tools.warnings.add(Warning::Backgrounds);
        stops.truncate(MAX_GRADIENT_STOPS);
    }
    let only = *stops.first()?;
    if stops.len() == 1 {
        stops.push(only);
    }
    let angle = match element.child("a:lin") {
        Some(line) => line.attr("ang").and_then(parse_number).unwrap_or(0.0) / 60_000.0,
        // One that goes out from the middle or a corner.
        None => {
            tools.warnings.add(Warning::Backgrounds);
            90.0
        }
    };
    Some(Gradient {
        stops,
        angle: angle.rem_euclid(360.0) as f32,
    })
}

fn picture(element: &Element, rels: &Relationships, tools: &mut Tools<'_>) -> Option<Background> {
    let blip = element.child("a:blip")?;
    let rel = blip
        .attr("r:embed")
        .and_then(|id| rels.by_id(id))
        .filter(|rel| !rel.external)?;
    let target = rel.target.clone();
    let Some(image) = tools.images.get(tools.parts, &target, tools.warnings) else {
        tools.warnings.add(Warning::Backgrounds);
        return None;
    };
    let changes = |rect: Option<&Element>| {
        rect.is_some_and(|rect| {
            rect.attrs
                .iter()
                .any(|(_, value)| percentage(value).is_some_and(|v| v != 0.0))
        })
    };
    let tile = element.child("a:tile");
    let tiled_otherwise = tile.is_some_and(|tile| {
        let number = |name: &str| tile.attr(name).and_then(parse_number);
        number("tx").unwrap_or(0.0) != 0.0
            || number("ty").unwrap_or(0.0) != 0.0
            || tile.attr("sx").and_then(percentage).unwrap_or(1.0) != 1.0
            || tile.attr("sy").and_then(percentage).unwrap_or(1.0) != 1.0
            || !matches!(tile.attr("flip"), None | Some("none"))
            || !matches!(tile.attr("algn"), None | Some("tl"))
    });
    let stretched = element
        .child("a:stretch")
        .and_then(|s| s.child("a:fillRect"));
    // What the picture is drawn with: paler, in other colours, cut.
    let effects = blip.elements().any(|effect| !effect.is("a:extLst"));
    if tiled_otherwise || effects || changes(element.child("a:srcRect")) || changes(stretched) {
        tools.warnings.add(Warning::Backgrounds);
    }
    Some(Background::Picture(BackgroundPicture {
        image,
        tile: tile.is_some(),
    }))
}
