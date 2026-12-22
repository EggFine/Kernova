//! Changing the element of a shape into what the shape is now.

use super::frames::{self, PROPS_ORDER};
use super::table;
use super::text::{TextPatch, solid};
use super::{Out, Pictures};
use crate::PptxError;
use crate::import::master::LayoutInfo;
use crate::import::shapes::ShapeSource;
use crate::import::styles::{Levels, inherited};
use crate::import::text::TextContext;
use crate::import::theme::ColorContext;
use crate::package::Relationships;
use crate::vocab::{DASHES, LINE_ENDS, placeholder_type};
use kernova_ooxml::tree::{Elem, Item};
use kernova_slides::{
    Color, Crop, Geometry, LineEnd, Outline, Picture, Placeholder, PlaceholderKind, Shape,
    ShapeKind,
};

const FILLS: &[&str] = &[
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
];
const LINE_ORDER: &[&str] = &[
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:pattFill",
    "a:prstDash",
    "a:custDash",
    "a:round",
    "a:bevel",
    "a:miter",
    "a:headEnd",
    "a:tailEnd",
    "a:extLst",
];
const SHAPE_ORDER: &[&str] = &["p:nvSpPr", "p:spPr", "p:style", "p:txBody", "p:extLst"];

/// What shapes on one slide are read with.
pub(super) struct Around<'s> {
    pub layout: &'s LayoutInfo,
    pub ours: &'s LayoutInfo,
    pub rels: &'s Relationships,
    pub pictures: &'s Pictures<'s>,
}

impl Around<'_> {
    pub fn context(&self) -> TextContext<'_> {
        TextContext {
            colors: self.layout.colors(),
            theme: &self.layout.master.theme,
            rels: self.rels,
        }
    }
}

/// What became of a shape's element.
#[derive(Default)]
pub(super) struct Patched {
    /// The new place of each of its paragraphs, if its text changed.
    pub paragraphs: Option<Vec<Option<usize>>>,
}

/// Whether two shapes are the same but for their ids.
pub(super) fn is_same(was: &Shape, now: &Shape, pictures: &Pictures<'_>) -> bool {
    was.name == now.name
        && was.frame == now.frame
        && was.placeholder == now.placeholder
        && is_same_kind(&was.kind, &now.kind, pictures)
}

fn is_same_kind(was: &ShapeKind, now: &ShapeKind, pictures: &Pictures<'_>) -> bool {
    match (was, now) {
        (ShapeKind::Picture(was), ShapeKind::Picture(now)) => {
            was.crop == now.crop && pictures.is_same(was.image, now.image)
        }
        (was, now) => was == now,
    }
}

/// Changes the element of a shape in `tree`, whose place is `sources[at]`,
/// from what it `was` read as to what it is `now`. Its placeholder is as it
/// should be already.
pub(super) fn patch(
    out: &mut Out<'_, '_>,
    tree: &mut Elem,
    sources: &mut [ShapeSource],
    at: usize,
    was: &Shape,
    now: &Shape,
    around: &Around<'_>,
) -> Result<Patched, PptxError> {
    let mut patched = Patched::default();
    let same_kind = is_same_kind(&was.kind, &now.kind, around.pictures);
    if !same_kind {
        // What newer programs show of it and what older ones do cannot both
        // follow.
        settle(tree, sources, at);
        if sources[at].card || !can_become(&was.kind, &now.kind) {
            // Something else is there now: another picture in a chart's
            // place.
            return replace(out, tree, &sources[at].path, now);
        }
    }
    let path = sources[at].path.clone();
    let twins = twins(tree, &path);
    if was.name != now.name {
        for path in &twins {
            if let Some(props) = frames::at_mut(tree, path).and_then(non_visual) {
                props.set_attr("name", &now.name);
            }
        }
    }
    if was.frame != now.frame {
        for path in &twins {
            let frame = frames::within(&now.frame, &frames::groups(tree, path));
            if let Some(elem) = frames::at_mut(tree, path) {
                frames::place(elem, &frame);
            }
        }
    }
    let Some(elem) = frames::at_mut(tree, &path) else {
        return Ok(patched);
    };
    if same_kind {
        return Ok(patched);
    }
    match (&was.kind, &now.kind) {
        (ShapeKind::Geometry(was_geometry), ShapeKind::Geometry(geometry)) => {
            patched.paragraphs = change_geometry(
                out,
                elem,
                was_geometry,
                geometry,
                now.placeholder,
                sources[at].levels.as_deref(),
                around,
            )?;
        }
        (ShapeKind::Picture(was), ShapeKind::Picture(now)) => {
            change_picture(out, elem, was, now, around.pictures)?;
        }
        (ShapeKind::Table(was), ShapeKind::Table(now)) => {
            table::patch(out, elem, was, now, around)?;
        }
        _ => {}
    }
    Ok(patched)
}

/// Whether an element can be changed from one kind of shape to another.
fn can_become(was: &ShapeKind, now: &ShapeKind) -> bool {
    matches!(
        (was, now),
        (ShapeKind::Geometry(_), ShapeKind::Geometry(_))
            | (ShapeKind::Picture(_), ShapeKind::Picture(_))
            | (ShapeKind::Table(_), ShapeKind::Table(_))
    )
}

/// Puts a new element where a shape's was, under the same number.
fn replace(
    out: &mut Out<'_, '_>,
    tree: &mut Elem,
    path: &[usize],
    now: &Shape,
) -> Result<Patched, PptxError> {
    let groups = frames::groups(tree, path);
    let Some(old) = frames::at_mut(tree, path) else {
        return Ok(Patched::default());
    };
    let id = id_of(old).unwrap_or(1);
    if let Some(mut elem) = out.new_shape(old, now, id)? {
        frames::place(&mut elem, &frames::within(&now.frame, &groups));
        *old = elem;
    }
    Ok(Patched::default())
}

/// Puts what the model read of the alternatives a shape is in in their
/// place. The places of the shapes after it follow.
fn settle(tree: &mut Elem, sources: &mut [ShapeSource], at: usize) {
    let path = sources[at].path.clone();
    let Some(end) = (1..path.len())
        .find(|end| frames::at(tree, &path[..*end]).is_some_and(|e| e.is("mc:AlternateContent")))
    else {
        return;
    };
    let (before, place, branch) = (&path[..end - 1], path[end - 1], path[end]);
    let Some(chosen) = frames::at(tree, &path[..=end]) else {
        return;
    };
    let chosen: Vec<Item> = chosen.elements().cloned().map(Item::from).collect();
    let count = chosen.len();
    let Some(outer) = frames::at_mut(tree, before) else {
        return;
    };
    let items = outer.items_mut();
    let slot = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.as_elem().is_some())
        .nth(place)
        .map(|(slot, _)| slot);
    let Some(slot) = slot else {
        return;
    };
    items.splice(slot..=slot, chosen);
    for source in sources.iter_mut() {
        let path = &mut source.path;
        if path.len() < end || &path[..end - 1] != before {
            continue;
        }
        if path[end - 1] == place && path.get(end) == Some(&branch) {
            let inner = path[end + 1];
            path.splice(end - 1..end + 2, [place + inner]);
        } else if path[end - 1] > place {
            path[end - 1] = path[end - 1] + count - 1;
        }
    }
    // They may hold others.
    settle(tree, sources, at);
}

/// The places of a shape's element and of those that stand for it in the
/// other alternatives.
fn twins(tree: &Elem, path: &[usize]) -> Vec<Vec<usize>> {
    let mut found = vec![path.to_vec()];
    for place in 0..path.len().saturating_sub(2) {
        let Some(outer) = frames::at(tree, &path[..=place]) else {
            break;
        };
        // Only where each alternative is one shape is it clear which is
        // which.
        if outer.is("mc:AlternateContent") && place + 3 == path.len() {
            for (index, branch) in outer.elements().enumerate() {
                if index != path[place + 1] && branch.elements().count() == 1 {
                    let mut twin = path[..=place].to_vec();
                    twin.extend([index, 0]);
                    found.push(twin);
                }
            }
        }
    }
    found
}

/// A shape's `p:cNvPr`, which has its number and name.
pub(super) fn non_visual(elem: &mut Elem) -> Option<&mut Elem> {
    let nv = elem.elements_mut().next()?;
    nv.elements_mut()
        .find(|props| props.is("p:cNvPr") || props.is("p14:cNvPr"))
}

/// The number of a shape in its slide.
pub(super) fn id_of(elem: &Elem) -> Option<u32> {
    let nv = elem.elements().next()?;
    let props = nv
        .elements()
        .find(|props| props.is("p:cNvPr") || props.is("p14:cNvPr"))?;
    props.attr("id")?.trim().parse().ok()
}

pub(super) fn set_placeholder(elem: &mut Elem, placeholder: Option<Placeholder>) {
    let Some(props) = elem
        .elements_mut()
        .next()
        .and_then(|nv| nv.child_mut("p:nvPr"))
    else {
        return;
    };
    let Some(placeholder) = placeholder else {
        props.remove("p:ph");
        return;
    };
    const ORDER: &[&str] = &[
        "p:ph",
        "a:audioCd",
        "a:wavAudioFile",
        "a:audioFile",
        "a:videoFile",
        "a:quickTimeFile",
        "p:custDataLst",
        "p:extLst",
    ];
    let ph = props.child_or_insert("p:ph", ORDER);
    ph.put_attr("type", placeholder_type(placeholder.kind));
    let index = (placeholder.index != 0).then(|| placeholder.index.to_string());
    ph.put_attr("idx", index.as_deref());
    ph.remove_attr("sz");
}

fn set_fill(props: &mut Elem, fill: Option<Color>, order: &[&str], colors: &ColorContext<'_>) {
    for name in FILLS {
        props.remove(name);
    }
    let fill = match fill {
        Some(color) => solid(props, color, colors),
        None => Elem::new(props.scope(), "a:noFill"),
    };
    props.insert_ordered(fill, order);
}

fn change_geometry(
    out: &mut Out<'_, '_>,
    elem: &mut Elem,
    was: &Geometry,
    now: &Geometry,
    placeholder: Option<Placeholder>,
    levels: Option<&Levels>,
    around: &Around<'_>,
) -> Result<Option<Vec<Option<usize>>>, PptxError> {
    if elem.is("p:cxnSp") && was.text != now.text {
        connector_to_shape(elem);
    }
    if was.text_box != now.text_box
        && let Some(nv) = elem.at_mut(&["p:nvSpPr", "p:cNvSpPr"])
    {
        nv.put_attr("txBox", now.text_box.then_some("1"));
    }
    if was.preset != now.preset
        || was.adjustments != now.adjustments
        || was.fill != now.fill
        || was.outline != now.outline
    {
        let colors = &around.context().colors;
        let props = elem.child_or_insert("p:spPr", SHAPE_ORDER);
        if was.preset != now.preset || was.adjustments != now.adjustments {
            set_preset(props, now, was.preset == now.preset);
        }
        if was.fill != now.fill {
            set_fill(props, now.fill, PROPS_ORDER, colors);
        }
        if was.outline != now.outline {
            set_outline(props, was.outline.as_ref(), now.outline.as_ref(), colors);
        }
    }
    if was.text == now.text {
        return Ok(None);
    }
    if elem.child("p:txBody").is_none() {
        let body = elem.fragment(
            "<p:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\"/><a:lstStyle/><a:p/></p:txBody>",
            "",
        );
        if let Some(Item::Elem(body)) = body.into_iter().next() {
            elem.insert_ordered(body, SHAPE_ORDER);
        }
    }
    let context = around.context();
    // Text in a shape with a style takes the style's colour.
    let font_color = elem
        .at(&["p:style", "a:fontRef"])
        .filter(|_| placeholder.is_none())
        .and_then(|font| context.colors.resolve_in(&font.to_xml()));
    let Some(body) = elem.child_mut("p:txBody") else {
        return Ok(None);
    };
    let indent = !matches!(
        placeholder.map(|p| p.kind),
        Some(PlaceholderKind::Body | PlaceholderKind::Object)
    );
    let mut patch = TextPatch {
        context: &context,
        font_color,
        inherited: &|level| inherited(placeholder, levels, level, around.layout, around.ours),
        link: &mut |target| out.link(target),
        indent,
    };
    patch.body(body, &was.text, &now.text).map(Some)
}

/// A line that gets text is a shape like others.
fn connector_to_shape(elem: &mut Elem) {
    let mut shape = Elem::new(elem.scope(), "p:sp");
    let id = id_of(elem).unwrap_or(1).to_string();
    let name = non_visual(elem)
        .and_then(|props| props.attr("name").map(str::to_owned))
        .unwrap_or_default();
    let mut nv = Elem::new(elem.scope(), "p:nvSpPr");
    nv.push(
        Elem::new(elem.scope(), "p:cNvPr")
            .with("id", id)
            .with("name", name),
    );
    nv.push(Elem::new(elem.scope(), "p:cNvSpPr"));
    nv.push(Elem::new(elem.scope(), "p:nvPr"));
    shape.push(nv);
    for name in ["p:spPr", "p:style"] {
        if let Some(child) = elem.child(name) {
            shape.push(child.clone());
        }
    }
    *elem = shape;
}

fn set_preset(props: &mut Elem, now: &Geometry, only_adjusted: bool) {
    let scope = props.scope().clone();
    let mut list = Elem::new(&scope, "a:avLst");
    for adjustment in &now.adjustments {
        list.push(
            Elem::new(&scope, "a:gd")
                .with("name", &adjustment.name)
                .with("fmla", format!("val {}", adjustment.value)),
        );
    }
    if only_adjusted && let Some(preset) = props.child_mut("a:prstGeom") {
        preset.put(list, &["a:avLst"]);
        return;
    }
    props.remove("a:custGeom");
    props.remove("a:prstGeom");
    let preset = Elem::new(&scope, "a:prstGeom")
        .with("prst", &now.preset)
        .holding(list);
    props.insert_ordered(preset, PROPS_ORDER);
}

fn set_outline(
    props: &mut Elem,
    was: Option<&Outline>,
    now: Option<&Outline>,
    colors: &ColorContext<'_>,
) {
    let line = props.child_or_insert("a:ln", PROPS_ORDER);
    let Some(now) = now else {
        set_fill(line, None, LINE_ORDER, colors);
        return;
    };
    if was.map(|was| was.color) != Some(now.color) {
        set_fill(line, Some(now.color), LINE_ORDER, colors);
    }
    if was.map(|was| was.width) != Some(now.width) {
        line.set_attr("w", now.width.to_string());
    }
    if was.map(|was| was.dash) != Some(now.dash) {
        line.remove("a:prstDash");
        line.remove("a:custDash");
        let dash = DASHES
            .iter()
            .find(|(dash, _)| *dash == now.dash)
            .map_or("solid", |(_, name)| name);
        let dash = Elem::new(line.scope(), "a:prstDash").with("val", dash);
        line.insert_ordered(dash, LINE_ORDER);
    }
    for (name, was, now) in [
        ("a:headEnd", was.map(|was| was.head), now.head),
        ("a:tailEnd", was.map(|was| was.tail), now.tail),
    ] {
        if was.unwrap_or(LineEnd::None) != now {
            let value = LINE_ENDS
                .iter()
                .find(|(end, _)| *end == now)
                .map_or("none", |(_, name)| name);
            line.child_or_insert(name, LINE_ORDER)
                .set_attr("type", value);
        }
    }
}

fn change_picture(
    out: &mut Out<'_, '_>,
    elem: &mut Elem,
    was: &Picture,
    now: &Picture,
    pictures: &Pictures<'_>,
) -> Result<(), PptxError> {
    // A shape can be filled with its picture.
    let holder = if elem.is("p:pic") {
        Some(elem)
    } else {
        elem.child_mut("p:spPr")
    };
    let Some(fill) = holder.and_then(|holder| {
        holder
            .elements_mut()
            .find(|fill| fill.is("p:blipFill") || fill.is("a:blipFill"))
    }) else {
        return Ok(());
    };
    const ORDER: &[&str] = &["a:blip", "a:srcRect", "a:tile", "a:stretch"];
    if !pictures.is_same(was.image, now.image)
        && let Some(id) = out.image(now.image)?
    {
        // What was done to the old picture is not done to the new one, and
        // the drawing it was made from is not its.
        let mut blip = Elem::new(fill.scope(), "a:blip");
        blip.set_attr("r:embed", id);
        fill.put(blip, ORDER);
    }
    if was.crop != now.crop {
        if now.crop.is_none() {
            fill.remove("a:srcRect");
        } else {
            set_crop(fill.child_or_insert("a:srcRect", ORDER), &now.crop);
        }
    }
    Ok(())
}

fn set_crop(rect: &mut Elem, crop: &Crop) {
    for (name, side) in [
        ("l", crop.left),
        ("t", crop.top),
        ("r", crop.right),
        ("b", crop.bottom),
    ] {
        let side = (side * 100_000.0).round() as i64;
        let side = (side != 0).then(|| side.to_string());
        rect.put_attr(name, side.as_deref());
    }
}
