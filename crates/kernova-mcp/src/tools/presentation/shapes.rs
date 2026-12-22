//! Shapes on a slide: where they are, how they look, and copying and
//! deleting them.

use super::measure::bounds;
use super::text::all_placed;
use super::*;
use kernova_slides::{
    Adjustment, Crop, Dash, LineEndKind, Outline, PRESET_GEOMETRIES, Placeholder, Table, ZOrder,
    is_preset_geometry,
};
use std::collections::HashMap;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Presentation>] = &[
    Tool {
        name: "arrange_shapes",
        title: "Arrange shapes",
        description: "Moves, sizes, turns, orders or aligns shapes. Lengths are centimetres from the slide's top left corner. A picture given only a width or only a height keeps its proportions; a table's columns and rows are sized with it. Give only what changes.",
        properties: || {
            with_place(
                json!({
                    "shapes": ids("Ids of the shapes."),
                    "move_x_cm": { "type": "number", "description": "Move the shapes this far to the right, or to the left if negative." },
                    "move_y_cm": { "type": "number", "description": "Move the shapes this far down, or up if negative." },
                    "rotation": { "type": "number", "minimum": -360, "maximum": 360, "description": "Turned clockwise by this many degrees, 0 for upright." },
                    "flip_horizontal": { "type": "boolean" },
                    "flip_vertical": { "type": "boolean" },
                    "order": {
                        "type": "string",
                        "enum": ["front", "back", "forward", "backward"],
                        "description": "In front of or behind all other shapes, or one step.",
                    },
                    "align": {
                        "type": "string",
                        "enum": ["left", "center", "right", "top", "middle", "bottom", "distribute_across", "distribute_down"],
                        "description": "Line the shapes up, or space three or more evenly.",
                    },
                    "align_to": {
                        "type": "string",
                        "enum": ["shapes", "slide"],
                        "description": "Whether to align among the shapes or to the slide. Defaults to the shapes if there are enough of them.",
                    },
                }),
                "the shape",
            )
        },
        required: &["shapes"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(arrange_shapes),
    },
    Tool {
        name: "format_shapes",
        title: "Format shapes",
        description: "Changes the look of shapes: fill, line, what shape they are, a picture's crop, and their name. Give only what changes. Text is formatted with format_slide_text, a table's cells with edit_slide_table.",
        properties: || {
            let mut properties = json!({
                "shapes": ids("Ids of the shapes."),
                "shape": { "type": "string", "description": SHAPES },
                "adjustments": {
                    "type": "object",
                    "additionalProperties": { "type": "integer" },
                    "description": "The handles that change a shape's form, by their DrawingML names, in 1/100000: {\"adj\": 50000} makes a roundRect's corners fully round. {} goes back to the usual form.",
                },
                "crop_percent": {
                    "type": "object",
                    "properties": {
                        "left": { "type": "number" },
                        "top": { "type": "number" },
                        "right": { "type": "number" },
                        "bottom": { "type": "number" },
                    },
                    "additionalProperties": false,
                    "description": "How much of a picture is cut off at each side, in percent of it; {} shows all of it. Its frame stays, so size it to match.",
                },
                "name": { "type": "string", "description": "The shape's name in the selection pane. For one shape only." },
            });
            for (name, input) in look_inputs() {
                properties[name] = input;
            }
            properties
        },
        required: &["shapes"],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(format_shapes),
    },
    Tool {
        name: "edit_shapes",
        title: "Copy or delete shapes",
        description: "Deletes shapes, or copies them: next to themselves, or to other slides at the same place, such as a logo that goes on every slide. Returns the ids of the copies.",
        properties: || {
            json!({
                "action": { "type": "string", "enum": ["copy", "delete"] },
                "shapes": ids("Ids of the shapes."),
                "to_slides": ids("copy: ids of the slides to copy to. Omit for the slide each is on."),
            })
        },
        required: &["action", "shapes"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(edit_shapes),
    },
];

/// What `shape` may be, for an agent.
pub(super) const SHAPES: &str = "A preset shape by its DrawingML name: rect, roundRect, ellipse, triangle, diamond, parallelogram, trapezoid, hexagon, rightArrow, leftArrow, upArrow, downArrow, leftRightArrow, chevron, homePlate, star5, heart, cloud, donut, can, cube, wedgeRectCallout, flowChartProcess, flowChartDecision, flowChartTerminator, flowChartDocument, mathPlus, and the others PowerPoint has.";

/// How far a copy lies from the shape it is of, as in the window: a
/// quarter of an inch, right and down.
const COPY_OFFSET: i64 = 228_600;

const DASHES: &[(&str, Dash)] = &[
    ("solid", Dash::Solid),
    ("dot", Dash::Dot),
    ("dash", Dash::Dash),
    ("long_dash", Dash::LongDash),
    ("dash_dot", Dash::DashDot),
    ("long_dash_dot", Dash::LongDashDot),
    ("long_dash_dot_dot", Dash::LongDashDotDot),
    ("system_dash", Dash::SystemDash),
    ("system_dot", Dash::SystemDot),
    ("system_dash_dot", Dash::SystemDashDot),
    ("system_dash_dot_dot", Dash::SystemDashDotDot),
];
const ENDS: &[(&str, LineEndKind)] = &[
    ("none", LineEndKind::None),
    ("triangle", LineEndKind::Triangle),
    ("stealth", LineEndKind::Stealth),
    ("diamond", LineEndKind::Diamond),
    ("oval", LineEndKind::Oval),
    ("arrow", LineEndKind::Arrow),
];

fn words<T>(choices: &[(&'static str, T)]) -> Vec<&'static str> {
    choices.iter().map(|(word, _)| *word).collect()
}

fn word<T: PartialEq>(choices: &[(&'static str, T)], choice: &T) -> &'static str {
    choices
        .iter()
        .find(|(_, each)| each == choice)
        .map_or("", |(word, _)| word)
}

/// The arguments of [`Look::from_args`], by their schemas.
pub(super) fn look_inputs() -> Vec<(&'static str, Value)> {
    vec![
        (
            "fill",
            json!({ "type": "string", "description": "Fill color as \"#RRGGBB\", or \"\" for none." }),
        ),
        (
            "line_color",
            json!({ "type": "string", "description": "Color of the outline, or of a line itself, as \"#RRGGBB\", or \"\" for no line." }),
        ),
        (
            "line_width_pt",
            json!({ "type": "number", "minimum": 0, "maximum": 1584 }),
        ),
        (
            "line_dash",
            json!({ "type": "string", "enum": words(DASHES) }),
        ),
        (
            "line_start",
            json!({ "type": "string", "enum": words(ENDS), "description": "What the start of a line looks like, \"triangle\" being the usual arrowhead." }),
        ),
        (
            "line_end",
            json!({ "type": "string", "enum": words(ENDS), "description": "What the end of a line looks like." }),
        ),
    ]
}

/// Changes to a shape's fill and line; `None` leaves a property alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Look {
    fill: Option<Option<Color>>,
    color: Option<Option<Color>>,
    width: Option<i64>,
    dash: Option<Dash>,
    start: Option<LineEndKind>,
    end: Option<LineEndKind>,
}

impl Look {
    pub fn from_args(args: &Args) -> Result<Self, ToolError> {
        let look = Look {
            fill: args.color("fill")?,
            color: args.color("line_color")?,
            width: args
                .number_in("line_width_pt", 0.0, 1584.0, "points")?
                .map(|points| (points * EMU_PER_POINT).round() as i64),
            dash: args.choice("line_dash", DASHES)?,
            start: args.choice("line_start", ENDS)?,
            end: args.choice("line_end", ENDS)?,
        };
        let lined = Look {
            fill: None,
            color: None,
            ..look.clone()
        };
        if look.color == Some(None) && lined != Look::default() {
            return Err(ToolError::new(
                "`line_color` \"\" takes the line away, so no other `line_` argument goes with it.",
            ));
        }
        Ok(look)
    }

    pub fn is_empty(&self) -> bool {
        *self == Look::default()
    }

    pub fn apply(&self, geometry: &mut Geometry) {
        if let Some(fill) = self.fill {
            geometry.fill = fill.into();
        }
        let line = Look {
            fill: None,
            ..self.clone()
        };
        match self.color {
            Some(None) => geometry.outline = None,
            _ if line.is_empty() => {}
            _ => {
                let outline = geometry.outline.get_or_insert_with(Outline::default);
                if let Some(Some(color)) = self.color {
                    outline.ink = color.into();
                }
                if let Some(width) = self.width {
                    outline.width = width;
                }
                if let Some(dash) = &self.dash {
                    outline.dash = dash.clone();
                }
                if let Some(start) = self.start {
                    outline.head.kind = start;
                }
                if let Some(end) = self.end {
                    outline.tail.kind = end;
                }
            }
        }
    }
}

/// A line by the names the tools take.
pub(super) fn outline_info(outline: &Outline) -> serde_json::Map<String, Value> {
    let mut info = serde_json::Map::new();
    info.insert("line_color".into(), json!(outline.ink));
    info.insert("line_width_pt".into(), json!(points(outline.width)));
    if outline.dash != Dash::Solid {
        info.insert("line_dash".into(), json!(word(DASHES, &outline.dash)));
    }
    if outline.head.kind != LineEndKind::None {
        info.insert("line_start".into(), json!(word(ENDS, &outline.head.kind)));
    }
    if outline.tail.kind != LineEndKind::None {
        info.insert("line_end".into(), json!(word(ENDS, &outline.tail.kind)));
    }
    info
}

/// The preset an agent named, whatever the case of its letters.
pub(super) fn preset(written: &str) -> Result<&'static str, ToolError> {
    let written = written.trim();
    if is_preset_geometry(written)
        && let Some(preset) = PRESET_GEOMETRIES.iter().find(|each| **each == written)
    {
        return Ok(preset);
    }
    PRESET_GEOMETRIES
        .iter()
        .find(|preset| preset.eq_ignore_ascii_case(written))
        .copied()
        .ok_or_else(|| {
            let start: String = written.to_lowercase().chars().take(4).collect();
            let near: Vec<&str> = PRESET_GEOMETRIES
                .iter()
                .filter(|preset| !start.is_empty() && preset.to_lowercase().contains(&start))
                .take(12)
                .copied()
                .collect();
            let near = if near.is_empty() {
                "rect, roundRect, ellipse, triangle, diamond, rightArrow, chevron, star5, line and text_box".to_owned()
            } else {
                near.join(", ")
            };
            ToolError::new(format!(
                "There is no shape called {written:?}. There are, among others: {near}."
            ))
        })
}

// ----- Arranging -------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Align {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
    Across,
    Down,
}

fn arrange_shapes(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let shapes = shapes_of(args, presentation)?;
    let place = Place::from_args(args)?;
    let shift = |name: &str| -> Result<i64, ToolError> {
        Ok(args
            .number_in(name, -MAX_CM, MAX_CM, "centimetres")?
            .map_or(0, emu))
    };
    let (dx, dy) = (shift("move_x_cm")?, shift("move_y_cm")?);
    if (place.x.is_some() && dx != 0) || (place.y.is_some() && dy != 0) {
        return Err(ToolError::new(
            "Give either where the shape goes, `x_cm` and `y_cm`, or how far it moves, `move_x_cm` and `move_y_cm`.",
        ));
    }
    let rotation = args.number_in("rotation", -360.0, 360.0, "degrees")?;
    let flip_h = args.bool("flip_horizontal")?;
    let flip_v = args.bool("flip_vertical")?;
    let order = args.choice(
        "order",
        &[
            ("front", ZOrder::Front),
            ("back", ZOrder::Back),
            ("forward", ZOrder::Forward),
            ("backward", ZOrder::Backward),
        ],
    )?;
    let align = args.choice(
        "align",
        &[
            ("left", Align::Left),
            ("center", Align::Center),
            ("right", Align::Right),
            ("top", Align::Top),
            ("middle", Align::Middle),
            ("bottom", Align::Bottom),
            ("distribute_across", Align::Across),
            ("distribute_down", Align::Down),
        ],
    )?;
    let to_slide = args.choice("align_to", &[("shapes", false), ("slide", true)])?;
    if to_slide.is_some() && align.is_none() {
        return Err(ToolError::new("`align_to` goes with `align`."));
    }
    let turns = rotation.is_some() || flip_h.is_some() || flip_v.is_some();
    if place.is_empty() && (dx, dy) == (0, 0) && !turns && order.is_none() && align.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give a place, a size, a move, rotation, a flip, order or align.",
        ));
    }
    if turns
        && let Some(table) = shapes
            .iter()
            .find(|shape| matches!(shape.kind, ShapeKind::Table(_)))
    {
        return Err(ToolError::new(format!(
            "{} is a table, which cannot be turned or mirrored.",
            table.id
        )));
    }
    // Everything is worked out here; the edit only puts it in place.
    let mut arranged: Vec<Shape> = shapes.iter().map(|shape| (*shape).clone()).collect();
    for shape in &mut arranged {
        resize(shape, place.width, place.height);
        let frame = &mut shape.frame;
        frame.x = place.x.unwrap_or(frame.x + dx);
        frame.y = place.y.unwrap_or(frame.y + dy);
        if let Some(rotation) = rotation {
            frame.rotation = rotation.rem_euclid(360.0);
        }
        frame.flip_h = flip_h.unwrap_or(frame.flip_h);
        frame.flip_v = flip_v.unwrap_or(frame.flip_v);
    }
    if let Some(how) = align {
        let on: Vec<SlideId> = shapes
            .iter()
            .filter_map(|shape| Some(presentation.slide_of(shape.id)?.id))
            .collect();
        if on.windows(2).any(|pair| pair[0] != pair[1]) {
            return Err(ToolError::new(
                "The shapes are on different slides. Align those of one slide at a time.",
            ));
        }
        let least = if matches!(how, Align::Across | Align::Down) {
            3
        } else {
            2
        };
        if to_slide == Some(false) && arranged.len() < least {
            return Err(ToolError::new(format!(
                "It takes {least} shapes or more to do that among them. Give more, or set align_to to \"slide\"."
            )));
        }
        let to_slide = to_slide.unwrap_or(arranged.len() < least);
        align_shapes(
            &mut arranged,
            how,
            to_slide.then(|| presentation.slide_size()),
        );
    }
    let ids: Vec<ShapeId> = shapes.iter().map(|shape| shape.id).collect();
    let moved = ids.clone();
    plan(
        open,
        move |tx| {
            for shape in &arranged {
                tx.update_shape(shape.id, |each| *each = shape.clone())?;
            }
            if let Some(order) = order {
                reorder(tx, &ids, order)?;
            }
            Ok(())
        },
        |after| all_placed(after, &moved),
    )
}

/// Gives a shape a new width or height: a picture given one keeps its
/// proportions, and a table's columns and rows take their share.
pub(super) fn resize(shape: &mut Shape, width: Option<i64>, height: Option<i64>) {
    let frame = shape.frame;
    let scaled = |length: i64, new: i64, old: i64| {
        if old <= 0 {
            length
        } else {
            (length as f64 * (new as f64 / old as f64)).round() as i64
        }
    };
    let (mut new_width, mut new_height) =
        (width.unwrap_or(frame.width), height.unwrap_or(frame.height));
    match (&mut shape.kind, width, height) {
        (ShapeKind::Picture(_), Some(width), None) => {
            new_height = scaled(frame.height, width, frame.width);
        }
        (ShapeKind::Picture(_), None, Some(height)) => {
            new_width = scaled(frame.width, height, frame.height);
        }
        (ShapeKind::Table(table), _, _) => {
            let (wide, tall) = table_size(table);
            if let Some(width) = width {
                for column in &mut table.columns {
                    *column = scaled(*column, width, wide);
                }
            }
            if let Some(height) = height {
                for row in &mut table.rows {
                    row.height = scaled(row.height, height, tall);
                }
            }
            if width.is_some() || height.is_some() {
                (new_width, new_height) = table_size(table);
            }
        }
        _ => {}
    }
    shape.frame.width = new_width;
    shape.frame.height = new_height;
}

/// What a table's columns and rows add up to.
pub(super) fn table_size(table: &Table) -> (i64, i64) {
    let sum = |lengths: &mut dyn Iterator<Item = i64>| lengths.fold(0, i64::saturating_add);
    (
        sum(&mut table.columns.iter().copied()),
        sum(&mut table.rows.iter().map(|row| row.height)),
    )
}

/// Lines shapes up by their bounds as they lie turned, or spaces them
/// evenly: on a slide of the given size, or among themselves.
fn align_shapes(shapes: &mut [Shape], how: Align, slide: Option<kernova_slides::SlideSize>) {
    let boxes: Vec<(f64, f64, f64, f64)> =
        shapes.iter().map(|shape| bounds(&shape.frame)).collect();
    // The start and end of the area, and of a shape, the way it goes.
    let across = matches!(
        how,
        Align::Left | Align::Center | Align::Right | Align::Across
    );
    let span = |(x, y, width, height): (f64, f64, f64, f64)| {
        if across {
            (x, x + width)
        } else {
            (y, y + height)
        }
    };
    let (from, to) = match slide {
        Some(size) => (0.0, if across { size.width } else { size.height } as f64),
        None => boxes
            .iter()
            .map(|each| span(*each))
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), (c, d)| {
                (a.min(c), b.max(d))
            }),
    };
    let mut starts: Vec<f64> = boxes.iter().map(|each| span(*each).0).collect();
    let length = |index: usize| {
        let (start, end) = span(boxes[index]);
        end - start
    };
    match how {
        Align::Left | Align::Top => starts.fill(from),
        Align::Right | Align::Bottom => {
            for (index, start) in starts.iter_mut().enumerate() {
                *start = to - length(index);
            }
        }
        Align::Center | Align::Middle => {
            for (index, start) in starts.iter_mut().enumerate() {
                *start = (from + to - length(index)) / 2.0;
            }
        }
        Align::Across | Align::Down => {
            let mut order: Vec<usize> = (0..shapes.len()).collect();
            order.sort_by(|a, b| starts[*a].total_cmp(&starts[*b]));
            let taken: f64 = (0..shapes.len()).map(length).sum();
            let free = to - from - taken;
            // One shape alone goes to the middle.
            let (mut at, gap) = if shapes.len() > 1 {
                (from, free / (shapes.len() - 1) as f64)
            } else {
                (from + free / 2.0, 0.0)
            };
            for index in order {
                starts[index] = at;
                at += length(index) + gap;
            }
        }
    }
    for ((shape, start), each) in shapes.iter_mut().zip(starts).zip(&boxes) {
        let shift = (start - span(*each).0).round() as i64;
        if across {
            shape.frame.x += shift;
        } else {
            shape.frame.y += shift;
        }
    }
}

/// Changes the order of shapes, which keep theirs among themselves.
fn reorder(tx: &mut Tx<'_>, shapes: &[ShapeId], order: ZOrder) -> Result<(), EditError> {
    // The shape next to `id`, one place forward or back.
    let beside = |tx: &Tx<'_>, id: ShapeId, forward: bool| -> Option<ShapeId> {
        let slide = tx.presentation().slide_of(id)?;
        let index = slide.shape_index(id)?;
        let index = if forward {
            index + 1
        } else {
            index.checked_sub(1)?
        };
        slide.shapes.get(index).map(|shape| shape.id)
    };
    match order {
        ZOrder::Front => shapes
            .iter()
            .try_for_each(|id| tx.reorder_shape(*id, order)),
        ZOrder::Back => shapes
            .iter()
            .rev()
            .try_for_each(|id| tx.reorder_shape(*id, order)),
        ZOrder::Forward => shapes
            .iter()
            .rev()
            .try_for_each(|id| match beside(tx, *id, true) {
                Some(next) if !shapes.contains(&next) => tx.reorder_shape(*id, order),
                _ => Ok(()),
            }),
        ZOrder::Backward => shapes
            .iter()
            .try_for_each(|id| match beside(tx, *id, false) {
                Some(next) if !shapes.contains(&next) => tx.reorder_shape(*id, order),
                _ => Ok(()),
            }),
    }
}

// ----- Looks -----------------------------------------------------------------------

fn format_shapes(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let shapes = shapes_of(args, open.content)?;
    let look = Look::from_args(args)?;
    let preset = args.str("shape")?.map(preset).transpose()?;
    let adjustments = args
        .get("adjustments")
        .map(|value| {
            let error = || {
                ToolError::new(
                    "`adjustments` must be an object of at most 16 whole numbers by their names, such as {\"adj\": 50000}.",
                )
            };
            let map = value.as_object().filter(|map| map.len() <= 16).ok_or_else(error)?;
            map.iter()
                .map(|(name, value)| {
                    let named = (1..=16).contains(&name.len())
                        && name.bytes().all(|b| b.is_ascii_alphanumeric());
                    let value = value.as_i64().and_then(|value| i32::try_from(value).ok());
                    match value.filter(|_| named) {
                        Some(value) => Ok(Adjustment {
                            name: name.clone(),
                            value,
                        }),
                        None => Err(error()),
                    }
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let crop = args
        .get("crop_percent")
        .map(|value| {
            let sides = Args::inside("crop_percent", value, &["left", "top", "right", "bottom"])?;
            let side = |name: &str| -> Result<f64, ToolError> {
                Ok(sides
                    .number_in(name, 0.0, 99.0, "percent")?
                    .unwrap_or(0.0)
                    / 100.0)
            };
            let crop = Crop {
                left: side("left")?,
                top: side("top")?,
                right: side("right")?,
                bottom: side("bottom")?,
            };
            if crop.left + crop.right > 0.99 || crop.top + crop.bottom > 0.99 {
                return Err(ToolError::new(
                    "`crop_percent` must leave some of the picture: opposite sides add up to at most 99.",
                ));
            }
            Ok(crop)
        })
        .transpose()?;
    let name = args.str("name")?.map(str::trim);
    if let Some(name) = name {
        if shapes.len() > 1 {
            return Err(ToolError::new("Name one shape at a time."));
        }
        if name.is_empty() || name.chars().count() > 255 || name.contains(char::is_control) {
            return Err(ToolError::new(
                "`name` must be one line of 1 to 255 characters.",
            ));
        }
    }
    let formed = preset.is_some() || adjustments.is_some();
    if look.is_empty() && !formed && crop.is_none() && name.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give fill, a line_ argument, shape, adjustments, crop_percent or name.",
        ));
    }
    for shape in &shapes {
        let id = shape.id;
        match &shape.kind {
            ShapeKind::Geometry(_) if crop.is_some() => {
                return Err(ToolError::new(format!(
                    "{id} is not a picture, so it cannot be cropped."
                )));
            }
            ShapeKind::Picture(_) if formed || !look.is_empty() => {
                return Err(ToolError::new(format!(
                    "{id} is a picture, which Kernova gives no fill, line or other shape. Put a shape behind it for a frame."
                )));
            }
            ShapeKind::Table(_) if formed || !look.is_empty() || crop.is_some() => {
                return Err(ToolError::new(format!(
                    "{id} is a table. Fill its cells and set its style with edit_slide_table."
                )));
            }
            _ => {}
        }
    }
    let ids: Vec<ShapeId> = shapes.iter().map(|shape| shape.id).collect();
    let changed = ids.clone();
    let name = name.map(str::to_owned);
    plan(
        open,
        move |tx| {
            for id in &ids {
                tx.update_shape(*id, |shape| {
                    if let Some(name) = &name {
                        shape.name.clone_from(name);
                    }
                    match &mut shape.kind {
                        ShapeKind::Geometry(geometry) => {
                            look.apply(geometry);
                            if let Some(preset) = preset {
                                // One preset's handles mean nothing to
                                // another.
                                if geometry.preset != preset {
                                    geometry.adjustments.clear();
                                }
                                geometry.preset = preset.to_owned();
                            }
                            if let Some(adjustments) = &adjustments {
                                geometry.adjustments.clone_from(adjustments);
                            }
                        }
                        ShapeKind::Picture(picture) => {
                            if let Some(crop) = crop {
                                picture.crop = crop;
                            }
                        }
                        ShapeKind::Table(_) => {}
                    }
                })?;
            }
            Ok(())
        },
        |after| all_placed(after, &changed),
    )
}

// ----- Copying and deleting --------------------------------------------------------

fn edit_shapes(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let copy = args
        .choice("action", &[("copy", true), ("delete", false)])?
        .ok_or_else(|| ToolError::new("`action` is required: \"copy\" or \"delete\"."))?;
    let shapes = shapes_of(args, presentation)?;
    let slides = slides_of(args, presentation, "to_slides")?;
    let ids: Vec<ShapeId> = shapes.iter().map(|shape| shape.id).collect();
    if !copy {
        if slides.is_some() {
            return Err(ToolError::new("`to_slides` goes with the action \"copy\"."));
        }
        let answer = json!({ "deleted": ids.iter().map(ShapeId::to_string).collect::<Vec<_>>() });
        return plan(
            open,
            move |tx| ids.iter().try_for_each(|id| tx.remove_shape(*id)),
            |_| answer,
        );
    }
    let count = shapes.len() * slides.as_ref().map_or(1, Vec::len);
    if count > MAX_AT_ONCE {
        return Err(ToolError::new(format!(
            "That makes {count} copies; make at most {MAX_AT_ONCE} at once."
        )));
    }
    let mut copies: Vec<(SlideId, Shape)> = Vec::new();
    // The placeholders each slide has, which a copy must not have twice.
    let mut taken: HashMap<SlideId, Vec<Placeholder>> = HashMap::new();
    let targets: Option<Vec<SlideId>> =
        slides.map(|slides| slides.into_iter().map(|slide| slide.id).collect());
    for shape in shapes {
        let own = presentation.slide_of(shape.id).map(|slide| slide.id);
        for slide in targets.clone().unwrap_or(own.into_iter().collect()) {
            let mut copy = shape.clone();
            if Some(slide) == own {
                copy.frame.x += COPY_OFFSET;
                copy.frame.y += COPY_OFFSET;
            }
            if let Some(placeholder) = copy.placeholder {
                let taken = taken.entry(slide).or_insert_with(|| {
                    presentation
                        .slide(slide)
                        .into_iter()
                        .flat_map(|slide| &slide.shapes)
                        .filter_map(|shape| shape.placeholder)
                        .collect()
                });
                if taken.contains(&placeholder) {
                    super::measure::own_sizes(&mut copy, presentation, shape.id);
                    copy.placeholder = None;
                } else {
                    taken.push(placeholder);
                }
            }
            copies.push((slide, copy));
        }
    }
    plan(
        open,
        move |tx| {
            copies
                .iter()
                .try_for_each(|(slide, shape)| tx.add_shape(*slide, shape.clone()).map(|_| ()))
        },
        |after| {
            let copies: Vec<Value> = after
                .slides()
                .iter()
                .flat_map(|slide| {
                    added_shapes(presentation, after, Some(slide.id))
                        .into_iter()
                        .map(|id| json!({ "slide": slide.id.to_string(), "id": id.to_string() }))
                })
                .collect();
            json!({ "copies": copies })
        },
    )
}
