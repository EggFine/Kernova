//! Putting things on a slide: text boxes, shapes, lines, tables and
//! pictures.

use super::measure::{placed, text_box_height};
use super::shapes::{Look, SHAPES, look_inputs, preset, resize, table_size};
use super::text::{first_format, paragraphs_input, paragraphs_like, paragraphs_of};
use super::*;
use kernova_slides::{
    Alignment, Crop, ImageData, Picture, Placeholder, PlaceholderKind, Table, TextBody,
    TextParagraph, VerticalAnchor,
};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Presentation>] = &[
    Tool {
        name: "add_slide_shape",
        title: "Add a text box or shape",
        description: "Adds a text box, a shape with or without text in it, or a line to a slide, in front of what is there. Text that belongs in a placeholder goes there with set_slide_text instead. Returns the new shape's id and place.",
        properties: || {
            let mut properties = with_place(
                json!({
                    "slide": id("Id of the slide."),
                    "shape": { "type": "string", "description": format!("\"text_box\" (the default), \"line\", \"straightConnector1\", or: {SHAPES}") },
                    "paragraphs": paragraphs_input("The text in it."),
                    "to_x_cm": { "type": "number", "description": "For a line: where it ends, `x_cm` and `y_cm` being where it starts." },
                    "to_y_cm": { "type": "number", "description": "For a line: where it ends." },
                    "name": { "type": "string", "description": "A name for the selection pane." },
                }),
                "it",
            );
            for (name, input) in look_inputs() {
                properties[name] = input;
            }
            properties
        },
        required: &["slide"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(add_slide_shape),
    },
    Tool {
        name: "add_slide_table",
        title: "Add a table to a slide",
        description: "Adds a table with its texts to a slide, in PowerPoint's usual table style. Without a place it goes into the slide's empty content placeholder, or in the middle of the slide. Returns its id; set_slide_table_cells and edit_slide_table change it.",
        properties: || {
            with_place(
                json!({
                    "slide": id("Id of the slide."),
                    "rows": {
                        "type": "array",
                        "items": { "type": "array", "items": { "type": "string" } },
                        "minItems": 1,
                        "description": "The rows, each an array of its cells' texts from left to right.",
                    },
                    "header_row": { "type": "boolean", "description": "Whether the first row is headings. Defaults to true." },
                    "banded_rows": { "type": "boolean", "description": "Whether every other row is shaded. Defaults to true." },
                }),
                "it",
            )
        },
        required: &["slide", "rows"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(add_slide_table),
    },
    Tool {
        name: "add_slide_picture",
        title: "Add a picture to a slide",
        description: "Adds a picture from a file to a slide. Without a place it goes into the slide's empty content or picture placeholder, as large as fits, or in the middle of the slide at its own size, made smaller to fit. Given only a width or only a height, it keeps its proportions. Returns its id and place.",
        properties: || {
            with_place(
                json!({
                    "path": { "type": "string", "description": "The picture file: PNG, JPEG, GIF, BMP or WebP. A relative path is taken from the directory kernova mcp runs in." },
                    "slide": id("Id of the slide."),
                }),
                "it",
            )
        },
        required: &["path", "slide"],
        hints: Hints::EDIT,
        reach: Reach::ReadsFile,
        run: Run::Edit(add_slide_picture),
    },
];

/// The size of a new text box and of a new shape where none is given:
/// four inches across, and an inch either way, as a click in the window
/// draws them.
const TEXT_BOX_WIDTH: i64 = 3_657_600;
const SHAPE_SIDE: i64 = 914_400;
/// The least height of a table's row, as the window makes them.
const ROW_HEIGHT: i64 = 365_760;
/// The most cells of a new table.
const MAX_CELLS: usize = 5_000;

/// The number for a new shape's name, as the window counts them.
fn number(slide: &Slide) -> usize {
    slide.shapes.len() + 2
}

/// A frame of the given size at a place, or in the middle of the slide the
/// way none is given.
fn frame_at(presentation: &Presentation, place: &Place, width: i64, height: i64) -> Frame {
    let size = presentation.slide_size();
    Frame::new(
        place.x.unwrap_or((size.width - width) / 2),
        place.y.unwrap_or((size.height - height) / 2),
        width,
        height,
    )
}

fn required_slide<'a>(args: &Args, presentation: &'a Presentation) -> Result<&'a Slide, ToolError> {
    slide_with(presentation, args.required_str("slide")?)
}

fn add_slide_shape(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let slide = required_slide(args, presentation)?;
    let written = paragraphs_of(args, "paragraphs")?.unwrap_or_default();
    let place = Place::from_args(args)?;
    let look = Look::from_args(args)?;
    let name = args.str("name")?.map(str::trim);
    if name.is_some_and(|name| {
        name.is_empty() || name.chars().count() > 255 || name.contains(char::is_control)
    }) {
        return Err(ToolError::new(
            "`name` must be one line of 1 to 255 characters.",
        ));
    }
    let end = |name: &str| -> Result<Option<i64>, ToolError> {
        Ok(args
            .number_in(name, -MAX_CM, MAX_CM, "centimetres")?
            .map(emu))
    };
    let (to_x, to_y) = (end("to_x_cm")?, end("to_y_cm")?);
    let preset = match args.str("shape")? {
        None | Some("text_box") => None,
        Some(written) => Some(preset(written)?),
    };
    let line = preset.is_some_and(is_line);
    if !line && (to_x.is_some() || to_y.is_some()) {
        return Err(ToolError::new(
            "`to_x_cm` and `to_y_cm` are for lines. Give this shape's size in `width_cm` and `height_cm`.",
        ));
    }
    if line && !written.is_empty() {
        return Err(ToolError::new(
            "A line holds no text. Add a text box beside it.",
        ));
    }
    let shape = match preset {
        None => {
            let text = TextBody {
                paragraphs: paragraphs_like(&written, &TextBody::default(), &Default::default()),
                ..TextBody::default()
            };
            let width = place.width.unwrap_or(TEXT_BOX_WIDTH);
            let height = place
                .height
                .unwrap_or_else(|| text_box_height(&text, width));
            let mut geometry = Geometry {
                text,
                text_box: true,
                ..Geometry::default()
            };
            look.apply(&mut geometry);
            Shape::new(
                ShapeId(0),
                format!("TextBox {}", number(slide)),
                frame_at(presentation, &place, width, height),
                ShapeKind::Geometry(geometry),
            )
        }
        Some(preset) => {
            let frame = if to_x.is_some() || to_y.is_some() {
                if place.width.is_some() || place.height.is_some() {
                    return Err(ToolError::new(
                        "Give either where the line ends, `to_x_cm` and `to_y_cm`, or its `width_cm` and `height_cm`.",
                    ));
                }
                let (Some(x), Some(y)) = (place.x, place.y) else {
                    return Err(ToolError::new(
                        "A line needs `x_cm` and `y_cm`, where it starts.",
                    ));
                };
                let (to_x, to_y) = (to_x.unwrap_or(x), to_y.unwrap_or(y));
                Frame {
                    flip_h: to_x < x,
                    flip_v: to_y < y,
                    ..Frame::new(x.min(to_x), y.min(to_y), (to_x - x).abs(), (to_y - y).abs())
                }
            } else {
                let width = place.width.unwrap_or(SHAPE_SIDE);
                let height = place.height.unwrap_or(if line { 0 } else { SHAPE_SIDE });
                frame_at(presentation, &place, width, height)
            };
            // The look the window gives a drawn shape, on a copy of the
            // presentation.
            let mut drawn = presentation.clone();
            let (new, _) = drawn
                .edit(Origin::Mcp, |tx| tx.add_geometry(slide.id, preset, frame))
                .map_err(|error| ToolError::new(format!("The shape cannot be drawn: {error}.")))?;
            let mut shape = drawn
                .shape(new)
                .cloned()
                .ok_or_else(|| ToolError::new("The shape cannot be drawn."))?;
            if let ShapeKind::Geometry(geometry) = &mut shape.kind {
                look.apply(geometry);
            }
            let first = first_format(&shape);
            if let ShapeKind::Geometry(geometry) = &mut shape.kind
                && !line
            {
                // Text sits in the shape's middle, centred.
                let centered = TextBody {
                    paragraphs: vec![TextParagraph {
                        alignment: Some(Alignment::Center),
                        ..TextParagraph::default()
                    }],
                    ..TextBody::default()
                };
                geometry.text.anchor = Some(VerticalAnchor::Middle);
                geometry.text.paragraphs = if written.is_empty() {
                    centered.paragraphs
                } else {
                    paragraphs_like(&written, &centered, &first)
                };
            }
            shape
        }
    };
    let mut shape = shape;
    if let Some(name) = name {
        shape.name = name.to_owned();
    }
    add(open, slide.id, None, shape, None)
}

/// Adds a shape to a slide, with the data of the picture it shows if it is
/// one, in place of an empty placeholder if one is given, whose place in
/// the slide's order it takes.
fn add(
    open: &OpenPresentation,
    slide: SlideId,
    instead_of: Option<ShapeId>,
    shape: Shape,
    picture: Option<ImageData>,
) -> Result<PreparedEdit, ToolError> {
    let before = open.content;
    plan(
        open,
        move |tx| {
            let mut shape = shape.clone();
            if let (ShapeKind::Picture(shown), Some(data)) = (&mut shape.kind, &picture) {
                shown.image = tx.add_image(data.clone())?;
            }
            let index = instead_of.and_then(|old| tx.presentation().slide(slide)?.shape_index(old));
            match (instead_of, index) {
                (Some(old), Some(index)) => {
                    tx.remove_shape(old)?;
                    tx.insert_shape(slide, index, shape)?;
                }
                _ => {
                    tx.add_shape(slide, shape)?;
                }
            }
            Ok(())
        },
        |after| {
            let new = added_shapes(before, after, Some(slide));
            let mut answer = new
                .first()
                .map_or_else(|| json!({}), |id| placed(after, *id));
            answer["slide"] = json!(slide.to_string());
            answer
        },
    )
}

/// The slide's first empty placeholder that takes any content, or content
/// of `kind`, as the window fills one.
fn empty_placeholder(
    slide: &Slide,
    kind: PlaceholderKind,
) -> Option<(ShapeId, Placeholder, Frame)> {
    slide.shapes.iter().find_map(|shape| {
        let placeholder = shape.placeholder?;
        let takes = placeholder.kind == PlaceholderKind::Object || placeholder.kind == kind;
        let empty = geometry(shape).is_some_and(|geometry| geometry.text.is_empty());
        (takes && empty).then_some((shape.id, placeholder, shape.frame))
    })
}

fn add_slide_table(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let slide = required_slide(args, presentation)?;
    let place = Place::from_args(args)?;
    let rows = super::tables::texts_of(args, "rows")?.ok_or_else(|| {
        ToolError::new("`rows` is required: [[\"季度\", \"收入\"], [\"一\", \"120\"]].")
    })?;
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if rows.is_empty() || columns == 0 {
        return Err(ToolError::new(
            "`rows` must have at least one row with at least one cell.",
        ));
    }
    let most = kernova_slides::MAX_TABLE_SIZE;
    if rows.len() > most || columns > most || rows.len() * columns > MAX_CELLS {
        return Err(ToolError::new(format!(
            "A new table has at most {most} rows, {most} columns and {MAX_CELLS} cells, and a slide shows far fewer."
        )));
    }
    let into = place
        .is_empty()
        .then(|| empty_placeholder(slide, PlaceholderKind::Table))
        .flatten();
    let size = presentation.slide_size();
    let tall = ROW_HEIGHT * rows.len() as i64;
    let frame = match into {
        Some((_, _, frame)) => Frame::new(
            frame.x,
            frame.y,
            frame.width,
            tall.min(frame.height.max(ROW_HEIGHT)),
        ),
        None => {
            // An inch and a half to a column, as far as the slide goes.
            let width = place.width.unwrap_or(
                (1_371_600 * columns as i64)
                    .min(size.width - 914_400)
                    .max(914_400),
            );
            let height = place
                .height
                .unwrap_or(tall.min(size.height - 914_400).max(ROW_HEIGHT));
            frame_at(presentation, &place, width, height)
        }
    };
    let mut table = Table::new(rows.len(), columns, frame.width, frame.height);
    table.first_row = args.bool("header_row")?.unwrap_or(true);
    table.band_rows = args.bool("banded_rows")?.unwrap_or(true);
    for (row, texts) in table.rows.iter_mut().zip(&rows) {
        for (cell, text) in row.cells.iter_mut().zip(texts) {
            if let Some(text) = text {
                cell.text = TextBody::from_text(text);
            }
        }
    }
    let (width, height) = table_size(&table);
    let mut shape = Shape::new(
        ShapeId(0),
        format!("Table {}", number(slide)),
        Frame {
            width,
            height,
            ..frame
        },
        ShapeKind::Table(table),
    );
    shape.placeholder = into.map(|(_, placeholder, _)| placeholder);
    add(open, slide.id, into.map(|(id, _, _)| id), shape, None)
}

fn add_slide_picture(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let data = args
        .str("data")?
        .ok_or_else(|| ToolError::new("`path` is required: the picture file to add."))?;
    let bytes = kernova_document::base64::decode(data)
        .ok_or_else(|| ToolError::new("The picture data is not base64."))?;
    let picture = ImageData::from_bytes(bytes).ok_or_else(|| {
        ToolError::new("The file is not a picture Kernova knows; use PNG, JPEG, GIF, BMP or WebP.")
    })?;
    let slide = required_slide(args, presentation)?;
    let place = Place::from_args(args)?;
    let into = place
        .is_empty()
        .then(|| empty_placeholder(slide, PlaceholderKind::Picture))
        .flatten();
    let (width, height) = picture.natural_size();
    let length = |points: f32| ((f64::from(points) * EMU_PER_POINT).round() as i64).max(1);
    let own = Frame::new(0, 0, length(width), length(height));
    let frame = match into {
        // As large as fits the placeholder, in its middle.
        Some((_, _, room)) => {
            let scale =
                (room.width as f64 / own.width as f64).min(room.height as f64 / own.height as f64);
            let width = (own.width as f64 * scale).round() as i64;
            let height = (own.height as f64 * scale).round() as i64;
            Frame::new(
                room.x + (room.width - width) / 2,
                room.y + (room.height - height) / 2,
                width,
                height,
            )
        }
        None => presentation.slide_size().fit(own.width, own.height),
    };
    let mut shape = Shape::new(
        ShapeId(0),
        format!("Picture {}", number(slide)),
        frame,
        ShapeKind::Picture(Picture {
            image: kernova_slides::ImageId(0),
            crop: Crop::default(),
        }),
    );
    if !place.is_empty() {
        resize(&mut shape, place.width, place.height);
        let (width, height) = (shape.frame.width, shape.frame.height);
        shape.frame = frame_at(presentation, &place, width, height);
    }
    shape.placeholder = into.map(|(_, placeholder, _)| placeholder);
    add(
        open,
        slide.id,
        into.map(|(id, _, _)| id),
        shape,
        Some(picture),
    )
}
