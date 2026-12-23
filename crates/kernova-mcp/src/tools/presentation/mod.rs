//! The tools for presentations.
//!
//! Slides and shapes go by their stable ids, written `s3` and `sh12`; a
//! slide's `number` is its place, counted from 1 as the user sees it.
//! Lengths are in centimetres from the slide's top left corner, font sizes
//! and lines in points, and a table's rows and columns count from 0.

mod add;
mod measure;
pub mod part;
#[cfg(test)]
mod part_tests;
mod read;
mod shapes;
mod slides;
mod tables;
mod text;

use super::Kind;
use super::args::{Args, ToolError};
use super::files::Files;
use super::registry::{self, File, Hints, Open, Reach, Run, Tool};
use super::text::{excerpt, round2};
use kernova_slides::{
    Color, EditError, Fill, Frame, Geometry, Origin, Presentation, Shape, ShapeId, ShapeKind,
    Slide, SlideId, Tx,
};
use serde_json::{Value, json};

impl File for Presentation {
    const KIND: Kind = Kind::Presentation;

    type Selection = PresentationSelection;
    type Tx<'a> = Tx<'a>;
    type EditError = EditError;

    const GROUPS: &'static [&'static [Tool<Self>]] = &[
        read::TOOLS,
        slides::TOOLS,
        add::TOOLS,
        shapes::TOOLS,
        text::TOOLS,
        tables::TOOLS,
        Files::<Self>::TOOLS,
        Files::<Self>::HEADLESS,
    ];

    fn make(&mut self, edit: registry::PreparedEdit<Self>) -> Result<Value, EditError> {
        Ok(self.edit(Origin::Ai, |tx| edit.apply(tx))?.0)
    }
}

/// What the user has selected in a presentation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresentationSelection {
    /// The slide shown; `None` in a presentation without slides.
    pub slide: Option<SlideId>,
    /// The slides chosen in the list of slides, if more than the one shown.
    pub slides: Vec<SlideId>,
    /// The shapes selected on the slide shown, from back to front.
    pub shapes: Vec<ShapeId>,
    /// The text selected in the shape being edited, if any is.
    pub text: Option<String>,
}

impl PresentationSelection {
    /// The slide shown and the shapes selected on it.
    pub fn new(slide: Option<SlideId>, shapes: Vec<ShapeId>) -> Self {
        PresentationSelection {
            slide,
            shapes,
            ..PresentationSelection::default()
        }
    }

    /// The slides chosen in the list of slides.
    pub fn slides(mut self, slides: Vec<SlideId>) -> Self {
        self.slides = slides;
        self
    }

    /// The text selected in the shape being edited.
    pub fn text(mut self, text: Option<String>) -> Self {
        self.text = text;
        self
    }
}

type OpenPresentation<'a> = Open<'a, Presentation>;
type PreparedEdit = registry::PreparedEdit<Presentation>;

/// The most slides, or shapes, one call changes.
const MAX_AT_ONCE: usize = 500;
/// The most characters of text one call sets.
const MAX_TEXT: usize = 100_000;
/// The furthest from the slide's corner, and the largest, a shape is put,
/// in centimetres. The largest slide is 142 cm wide.
const MAX_CM: f64 = 500.0;

// ----- Lengths ---------------------------------------------------------------------

const EMU_PER_CM: f64 = 360_000.0;
const EMU_PER_POINT: f64 = 12_700.0;

/// A length in EMU as centimetres, to two decimals.
fn cm(emu: i64) -> f64 {
    (emu as f64 / EMU_PER_CM * 100.0).round() / 100.0
}

fn emu(cm: f64) -> i64 {
    (cm * EMU_PER_CM).round() as i64
}

/// A length in EMU as points, to two decimals.
fn points(emu: i64) -> f64 {
    (emu as f64 / EMU_PER_POINT * 100.0).round() / 100.0
}

// ----- What several tools take -----------------------------------------------------

/// An argument that is an id.
fn id(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// An argument that is a list of ids.
fn ids(description: &str) -> Value {
    json!({
        "type": "array",
        "items": { "type": "string" },
        "minItems": 1,
        "description": description,
    })
}

/// An argument that is a first and last row or column, from 0.
fn span_input(description: &str) -> Value {
    json!({
        "type": "array",
        "items": { "type": "integer", "minimum": 0 },
        "minItems": 2,
        "maxItems": 2,
        "description": description,
    })
}

/// The slide with the id an agent wrote, such as `s3`.
fn slide_with<'a>(presentation: &'a Presentation, written: &str) -> Result<&'a Slide, ToolError> {
    let id = written
        .trim()
        .strip_prefix('s')
        .filter(|number| number.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|number| number.parse().ok())
        .map(SlideId)
        .ok_or_else(|| {
            ToolError::new(format!(
                "{written:?} is not a slide's id; ids look like \"s3\" and are not slide numbers. get_presentation lists them."
            ))
        })?;
    presentation.slide(id).ok_or_else(|| {
        ToolError::new(format!(
            "There is no slide {id}. The presentation may have changed: call get_presentation for the current slides."
        ))
    })
}

/// The shape with the id an agent wrote, such as `sh12`.
fn shape_with<'a>(presentation: &'a Presentation, written: &str) -> Result<&'a Shape, ToolError> {
    let id = written
        .trim()
        .strip_prefix("sh")
        .filter(|number| number.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|number| number.parse().ok())
        .map(ShapeId)
        .ok_or_else(|| {
            ToolError::new(format!(
                "{written:?} is not a shape's id; ids look like \"sh12\". read_slides lists them."
            ))
        })?;
    presentation.shape(id).ok_or_else(|| {
        ToolError::new(format!(
            "There is no shape {id}. The presentation may have changed: read the slide again for its current shapes."
        ))
    })
}

/// The slides the argument `name` lists, each once, in the order given.
fn slides_of<'a>(
    args: &Args,
    presentation: &'a Presentation,
    name: &str,
) -> Result<Option<Vec<&'a Slide>>, ToolError> {
    let Some(written) = args.str_list(name)? else {
        return Ok(None);
    };
    let mut slides: Vec<&Slide> = Vec::new();
    for id in written {
        let slide = slide_with(presentation, id)?;
        if !slides.iter().any(|each| each.id == slide.id) {
            slides.push(slide);
        }
    }
    check_list(name, slides.len())?;
    Ok(Some(slides))
}

/// The shapes the argument `shapes` lists, each once, from the first slide
/// to the last and from back to front.
fn shapes_of<'a>(args: &Args, presentation: &'a Presentation) -> Result<Vec<&'a Shape>, ToolError> {
    let written = args
        .str_list("shapes")?
        .ok_or_else(|| ToolError::new("`shapes` is required: the ids of the shapes."))?;
    let mut shapes: Vec<&Shape> = Vec::new();
    for id in written {
        let shape = shape_with(presentation, id)?;
        if !shapes.iter().any(|each| each.id == shape.id) {
            shapes.push(shape);
        }
    }
    check_list("shapes", shapes.len())?;
    shapes.sort_by_key(|shape| presentation.shape_location(shape.id));
    Ok(shapes)
}

fn check_list(name: &str, count: usize) -> Result<(), ToolError> {
    if count == 0 {
        return Err(ToolError::new(format!(
            "`{name}` must list at least one id."
        )));
    }
    if count > MAX_AT_ONCE {
        return Err(ToolError::new(format!(
            "`{name}` lists {count} ids; give at most {MAX_AT_ONCE} at once."
        )));
    }
    Ok(())
}

/// Where new or moved slides go, from the argument `after`: after a slide,
/// first with "start", or last without one. Gives the index they start at.
fn slide_place(args: &Args, presentation: &Presentation) -> Result<usize, ToolError> {
    match args.str("after")?.map(str::trim) {
        None => Ok(presentation.slides().len()),
        Some("start") => Ok(0),
        Some(written) => {
            let slide = slide_with(presentation, written)?;
            let index = presentation.slide_index(slide.id).unwrap_or(0);
            Ok(index + 1)
        }
    }
}

/// The first and last row or column of the argument `name`, from 0, in a
/// table that has `count` of them.
fn span_of(
    args: &Args,
    name: &str,
    count: usize,
) -> Result<Option<std::ops::RangeInclusive<usize>>, ToolError> {
    let Some(pair) = args.integer_list(name, 0, count as u64 - 1)? else {
        return Ok(None);
    };
    match pair[..] {
        [first, last] if first <= last => Ok(Some(first as usize..=last as usize)),
        _ => Err(ToolError::new(format!(
            "`{name}` must be the first and last index, from 0, such as [0, 1]."
        ))),
    }
}

/// A table's cells within the rows and columns the arguments `rows` and
/// `columns` give, or all of them.
fn cells_of(
    args: &Args,
    table: &kernova_slides::Table,
) -> Result<
    (
        std::ops::RangeInclusive<usize>,
        std::ops::RangeInclusive<usize>,
    ),
    ToolError,
> {
    let (rows, columns) = (table.rows.len(), table.columns.len());
    Ok((
        span_of(args, "rows", rows)?.unwrap_or(0..=rows - 1),
        span_of(args, "columns", columns)?.unwrap_or(0..=columns - 1),
    ))
}

/// Where the agent wants a shape, as far as it says.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    x: Option<i64>,
    y: Option<i64>,
    width: Option<i64>,
    height: Option<i64>,
}

impl Place {
    fn from_args(args: &Args) -> Result<Self, ToolError> {
        let place = |name: &str, min: f64| -> Result<Option<i64>, ToolError> {
            Ok(args.number_in(name, min, MAX_CM, "centimetres")?.map(emu))
        };
        Ok(Place {
            x: place("x_cm", -MAX_CM)?,
            y: place("y_cm", -MAX_CM)?,
            width: place("width_cm", 0.0)?,
            height: place("height_cm", 0.0)?,
        })
    }

    fn is_empty(&self) -> bool {
        *self == Place::default()
    }
}

/// The arguments of [`Place::from_args`], by their schemas.
fn place_inputs(what: &str) -> [(&'static str, Value); 4] {
    let number = |description: String| json!({ "type": "number", "description": description });
    [
        (
            "x_cm",
            number(format!("How far {what} is from the slide's left edge.")),
        ),
        (
            "y_cm",
            number(format!("How far {what} is from the slide's top edge.")),
        ),
        ("width_cm", number("Its width in centimetres.".to_owned())),
        ("height_cm", number("Its height in centimetres.".to_owned())),
    ]
}

/// A schema's properties: those given and [`place_inputs`].
fn with_place(mut properties: Value, what: &str) -> Value {
    for (name, input) in place_inputs(what) {
        properties[name] = input;
    }
    properties
}

/// Whether PowerPoint draws a preset from one end to the other: its lines
/// and connectors.
fn is_line(preset: &str) -> bool {
    preset == "line" || preset == "lineInv" || preset.contains("Connector")
}

fn geometry(shape: &Shape) -> Option<&Geometry> {
    match &shape.kind {
        ShapeKind::Geometry(geometry) => Some(geometry),
        _ => None,
    }
}

// ----- Making an edit --------------------------------------------------------------

/// An edit worked out on a copy of the presentation first, so that whatever
/// it refuses is refused now, and the answer tells how things lie after it.
fn plan(
    open: &OpenPresentation,
    change: impl Fn(&mut Tx<'_>) -> Result<(), EditError> + 'static,
    answer: impl FnOnce(&Presentation) -> Value,
) -> Result<PreparedEdit, ToolError> {
    let mut after = open.content.clone();
    let ((), made) = after.edit(Origin::Mcp, &change).map_err(|error| {
        ToolError::new(format!("The presentation does not allow this: {error}."))
    })?;
    let mut answer = answer(&after);
    if made.is_empty() {
        answer["changed"] = json!(false);
    }
    Ok(PreparedEdit::new(move |tx| {
        change(tx)?;
        Ok(answer)
    }))
}

/// The shapes an edit added to a slide, or to any with `None`: those the
/// presentation did not have before.
fn added_shapes(
    before: &Presentation,
    after: &Presentation,
    slide: Option<SlideId>,
) -> Vec<ShapeId> {
    after
        .shapes()
        .filter(|(on, shape)| {
            slide.is_none_or(|slide| slide == on.id) && before.shape(shape.id).is_none()
        })
        .map(|(_, shape)| shape.id)
        .collect()
}

#[cfg(test)]
mod tests;
