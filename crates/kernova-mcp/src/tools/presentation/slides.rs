//! Slides as wholes: adding, ordering, copying and deleting them, their
//! layout, background, notes, size and footers.

use super::measure::{Master, placed};
use super::read::{LAYOUTS, layout_word, placeholder_word, slide_info};
use super::shapes::table_size;
use super::text::{MAX_PLACED, Written, paragraphs_input, paragraphs_like, paragraphs_of};
use super::*;
use kernova_slides::{
    Alignment, Layout, MAX_FONT_SIZE, MIN_FONT_SIZE, Placeholder, PlaceholderKind, RunFormat,
    SlideSize, Spacing, TextBody, TextParagraph, TextRun,
};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Presentation>] = &[
    Tool {
        name: "add_slides",
        title: "Add slides",
        description: "Adds one or more slides, each with a layout and the text for its placeholders, so that a whole deck can be written in one call. Returns each slide's id and the ids of its placeholders, and tells where text is likely too long for its place. Tables, pictures and shapes are added afterwards with the add_slide_ tools.",
        properties: || {
            json!({
                "slides": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "layout": {
                                "type": "string",
                                "enum": ["title", "title_and_content", "section_header", "two_content", "title_only", "blank"],
                                "description": "\"title\" is a cover with a title and subtitle. Defaults to \"title_and_content\".",
                            },
                            "title": { "type": "string" },
                            "paragraphs": paragraphs_input("The text under the title: the subtitle of a cover, the list of a content slide, the left one of two."),
                            "second_paragraphs": paragraphs_input("two_content: the text on the right."),
                            "notes": { "type": "string", "description": "Speaker notes (备注)." },
                            "background": { "type": "string", "description": "Background color as \"#RRGGBB\"." },
                        },
                        "additionalProperties": false,
                    },
                    "minItems": 1,
                    "maxItems": MAX_NEW,
                    "description": "The slides to add, in order.",
                },
                "after": id("Id of the slide to add them after, or \"start\". Omit to add them at the end."),
            })
        },
        required: &["slides"],
        hints: Hints::EDIT,
        reach: Reach::OpenFile,
        run: Run::Edit(add_slides),
    },
    Tool {
        name: "edit_slides",
        title: "Move, copy or delete slides",
        description: "Moves, duplicates or deletes slides. Returns the slides in their new order.",
        properties: || {
            json!({
                "action": { "type": "string", "enum": ["move", "duplicate", "delete"] },
                "slides": ids("Ids of the slides. Moved slides end up in the order given here."),
                "after": id("move, duplicate: id of the slide to put them after, or \"start\". Omit to move them to the end, or to put copies after the last slide copied."),
            })
        },
        required: &["action", "slides"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(edit_slides),
    },
    Tool {
        name: "set_slide_properties",
        title: "Set slides' layout, background and notes",
        description: "Changes the layout, background or speaker notes of slides, or hides them from the slide show. Changing the layout moves what the placeholders hold to the new layout's places and adds the placeholders it lacks; giving a slide the layout it has puts its placeholders back in place (重设).",
        properties: || {
            json!({
                "slides": ids("Ids of the slides."),
                "all_slides": { "type": "boolean", "description": "In place of `slides`: change every slide." },
                "layout": {
                    "type": "string",
                    "enum": ["title", "title_and_content", "section_header", "two_content", "title_only", "blank"],
                },
                "background": { "type": "string", "description": "Background color as \"#RRGGBB\", or \"\" for the theme's." },
                "hidden": { "type": "boolean", "description": "Leave the slides out of the slide show." },
                "notes": { "type": "string", "description": "The speaker notes of one slide, replacing those it has, or \"\" for none." },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_slide_properties),
    },
    Tool {
        name: "set_slide_size",
        title: "Set the slide size",
        description: "Changes the size of all slides (幻灯片大小), and scales what is on them to it.",
        properties: || {
            json!({
                "size": { "type": "string", "enum": ["16:9", "4:3", "16:10"], "description": "A usual size, or give width_cm and height_cm. 16:9 is 33.87 × 19.05 cm." },
                "width_cm": { "type": "number", "minimum": 2.54, "maximum": 142.24 },
                "height_cm": { "type": "number", "minimum": 2.54, "maximum": 142.24 },
                "content": {
                    "type": "string",
                    "enum": ["fit", "fill", "keep"],
                    "description": "\"fit\" (the default) scales it so that all of it stays on the slide (确保适合), \"fill\" so that it fills the slide, which may put some of it past the edges (最大化), \"keep\" leaves it as it is.",
                },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_slide_size),
    },
    Tool {
        name: "set_slide_footers",
        title: "Set slide numbers, footer and date",
        description: "Shows or removes the slide number, a footer text and a date at the bottom of slides (页眉和页脚). Give only what changes.",
        properties: || {
            json!({
                "slides": ids("Ids of the slides. Omit for all of them, but for title slides."),
                "slide_number": { "type": "boolean", "description": "Show the slide's number." },
                "footer": { "type": "string", "description": "The footer text, or \"\" for none." },
                "date": { "type": "string", "description": "The date as it is to show, such as \"2026年3月1日\", or \"\" for none." },
                "date_updates": { "type": "boolean", "description": "Have PowerPoint write the current date in its place when it opens the file. Defaults to false." },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_slide_footers),
    },
];

/// The most slides one call adds.
const MAX_NEW: usize = 100;
/// The most slides of the new order an answer lists.
const MAX_LISTED: usize = 300;

// ----- Adding ----------------------------------------------------------------------

/// A slide to add.
struct New {
    layout: Layout,
    title: Option<Written>,
    /// The paragraphs of its content placeholders, in their order.
    contents: Vec<Option<Vec<Written>>>,
    notes: String,
    background: Option<Color>,
}

impl New {
    fn from_args(entry: &Args) -> Result<Self, ToolError> {
        let layout = entry
            .choice("layout", LAYOUTS)?
            .unwrap_or(Layout::TitleAndContent);
        let word = layout_word(layout);
        let kinds: Vec<PlaceholderKind> = layout
            .placeholders(SlideSize::default())
            .iter()
            .map(|template| template.placeholder.kind)
            .collect();
        let title = entry.str("title")?.map(Written::plain);
        if title.is_some() && !kinds.iter().any(|kind| kind.is_title()) {
            return Err(ToolError::new(format!(
                "The layout {word:?} has no title. Pick another, or add a text box afterwards."
            )));
        }
        let contents = vec![
            paragraphs_of(entry, "paragraphs")?,
            paragraphs_of(entry, "second_paragraphs")?,
        ];
        let room = kinds.iter().filter(|kind| !kind.is_title()).count();
        let given = contents
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |i| i + 1);
        if given > room {
            return Err(ToolError::new(match room {
                0 => format!(
                    "The layout {word:?} has no place for `paragraphs`. Use \"title_and_content\", or add a text box afterwards."
                ),
                _ => format!(
                    "The layout {word:?} has one place for text. Use \"two_content\" for `second_paragraphs`."
                ),
            }));
        }
        let notes = entry.str("notes")?.unwrap_or_default().to_owned();
        super::text::check_length(notes.len())?;
        Ok(New {
            layout,
            title,
            contents,
            notes,
            background: entry.color("background")?.flatten(),
        })
    }

    fn put(&self, tx: &mut Tx<'_>, index: usize) -> Result<(), EditError> {
        let id = tx.add_slide(index, self.layout)?;
        let shapes: Vec<(ShapeId, bool)> = tx
            .presentation()
            .slide(id)
            .into_iter()
            .flat_map(|slide| &slide.shapes)
            .map(|shape| (shape.id, shape.is_title()))
            .collect();
        let write = |tx: &mut Tx<'_>, shape: ShapeId, written: &[Written]| {
            let paragraphs = paragraphs_like(written, &TextBody::default(), &RunFormat::default());
            tx.set_paragraphs(shape, paragraphs)
        };
        if let Some(title) = &self.title
            && let Some((shape, _)) = shapes.iter().find(|(_, title)| *title)
        {
            write(tx, *shape, std::slice::from_ref(title))?;
        }
        let contents = shapes.iter().filter(|(_, title)| !title);
        for ((shape, _), written) in contents.zip(&self.contents) {
            if let Some(written) = written {
                write(tx, *shape, written)?;
            }
        }
        if !self.notes.is_empty() {
            tx.set_notes(id, &self.notes)?;
        }
        if let Some(color) = self.background {
            tx.set_background(id, Some(Background::Solid(color)))?;
        }
        Ok(())
    }
}

fn add_slides(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let names = [
        "layout",
        "title",
        "paragraphs",
        "second_paragraphs",
        "notes",
        "background",
    ];
    let entries = args
        .objects("slides", &names)?
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| {
            ToolError::new(
                "`slides` is required: the slides to add, such as [{\"title\": \"目录\", \"paragraphs\": [\"背景\", \"方案\"]}].",
            )
        })?;
    if entries.len() > MAX_NEW {
        return Err(ToolError::new(format!(
            "Add at most {MAX_NEW} slides at once; make several calls for more."
        )));
    }
    let slides = entries
        .iter()
        .map(New::from_args)
        .collect::<Result<Vec<_>, _>>()?;
    let at = slide_place(args, presentation)?;
    let count = slides.len();
    plan(
        open,
        move |tx| {
            slides
                .iter()
                .enumerate()
                .try_for_each(|(index, slide)| slide.put(tx, at + index))
        },
        |after| {
            let added: Vec<Value> = after
                .slides()
                .iter()
                .enumerate()
                .skip(at)
                .take(count)
                .map(|(index, slide)| {
                    let shapes: Vec<Value> = slide
                        .shapes
                        .iter()
                        .map(|shape| {
                            let mut entry = json!({ "id": shape.id.to_string() });
                            if let Some(placeholder) = shape.placeholder {
                                entry["placeholder"] = json!(placeholder_word(placeholder.kind));
                            }
                            if let Some(over) = placed(after, shape.id).get("text_overflows") {
                                entry["text_overflows"] = over.clone();
                            }
                            entry
                        })
                        .collect();
                    json!({ "id": slide.id.to_string(), "number": index + 1, "shapes": shapes })
                })
                .collect();
            json!({ "added": added, "slides_total": after.slides().len() })
        },
    )
}

// ----- Ordering, copying, deleting -------------------------------------------------

/// The slides in their order, for an answer.
fn order(before: &Presentation, after: &Presentation) -> Value {
    let slides: Vec<Value> = after
        .slides()
        .iter()
        .enumerate()
        .take(MAX_LISTED)
        .map(|(index, slide)| {
            let mut entry = json!({
                "id": slide.id.to_string(),
                "number": index + 1,
                "title": slide.title().map(|title| excerpt(&title, 0..0, 60)),
            });
            if before.slide(slide.id).is_none() {
                entry["added"] = json!(true);
            }
            entry
        })
        .collect();
    json!({ "slides_total": after.slides().len(), "slides": slides })
}

fn edit_slides(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    #[derive(Clone, Copy, PartialEq)]
    enum Action {
        Move,
        Duplicate,
        Delete,
    }
    let presentation = open.content;
    let action = args
        .choice(
            "action",
            &[
                ("move", Action::Move),
                ("duplicate", Action::Duplicate),
                ("delete", Action::Delete),
            ],
        )?
        .ok_or_else(|| {
            ToolError::new("`action` is required: \"move\", \"duplicate\" or \"delete\".")
        })?;
    let slides: Vec<SlideId> = slides_of(args, presentation, "slides")?
        .ok_or_else(|| ToolError::new("`slides` is required: the ids of the slides."))?
        .into_iter()
        .map(|slide| slide.id)
        .collect();
    let has_after = args.str("after")?.is_some();
    let place = slide_place(args, presentation)?;
    match action {
        Action::Delete => {
            if has_after {
                return Err(ToolError::new(
                    "`after` goes with \"move\" and \"duplicate\".",
                ));
            }
            plan(
                open,
                move |tx| slides.iter().try_for_each(|id| tx.delete_slide(*id)),
                |after| order(presentation, after),
            )
        }
        Action::Move => {
            // The slide they follow, if any; it must not move itself.
            let after = place
                .checked_sub(1)
                .and_then(|index| presentation.slides().get(index))
                .map(|slide| slide.id);
            if has_after && after.is_some_and(|after| slides.contains(&after)) {
                return Err(ToolError::new(
                    "`after` is one of the slides to move. Give the slide they are to follow.",
                ));
            }
            let mut order_now: Vec<SlideId> = presentation
                .slides()
                .iter()
                .map(|slide| slide.id)
                .filter(|id| !slides.contains(id))
                .collect();
            let at = if has_after {
                after
                    .and_then(|after| order_now.iter().position(|id| *id == after))
                    .map_or(0, |index| index + 1)
            } else {
                order_now.len()
            };
            order_now.splice(at..at, slides);
            plan(
                open,
                move |tx| {
                    order_now
                        .iter()
                        .enumerate()
                        .try_for_each(|(index, id)| tx.move_slide(*id, index))
                },
                |after| order(presentation, after),
            )
        }
        Action::Duplicate => {
            let mut copied: Vec<(usize, Slide)> = slides
                .iter()
                .filter_map(|id| {
                    let index = presentation.slide_index(*id)?;
                    Some((index, presentation.slides()[index].clone()))
                })
                .collect();
            copied.sort_by_key(|(index, _)| *index);
            let at = if has_after {
                place
            } else {
                copied.last().map_or(0, |(index, _)| index + 1)
            };
            plan(
                open,
                move |tx| {
                    copied
                        .iter()
                        .enumerate()
                        .try_for_each(|(index, (_, slide))| {
                            tx.insert_slide(at + index, slide.clone()).map(|_| ())
                        })
                },
                |after| order(presentation, after),
            )
        }
    }
}

// ----- Properties ------------------------------------------------------------------

fn set_slide_properties(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let all = args.bool("all_slides")?.unwrap_or(false);
    let slides: Vec<SlideId> = match (slides_of(args, presentation, "slides")?, all) {
        (Some(_), true) => {
            return Err(ToolError::new("Give either `slides` or all_slides: true."));
        }
        (Some(slides), false) => slides.iter().map(|slide| slide.id).collect(),
        (None, true) => presentation.slides().iter().map(|slide| slide.id).collect(),
        (None, false) => {
            return Err(ToolError::new(
                "`slides` is required: the ids of the slides, or all_slides: true.",
            ));
        }
    };
    let layout = args.choice("layout", LAYOUTS)?;
    let background = args.color("background")?;
    let hidden = args.bool("hidden")?;
    let notes = args.str("notes")?.map(str::to_owned);
    if layout.is_none() && background.is_none() && hidden.is_none() && notes.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give layout, background, hidden or notes.",
        ));
    }
    if let Some(notes) = &notes {
        if slides.len() != 1 {
            return Err(ToolError::new("Set the notes of one slide at a time."));
        }
        super::text::check_length(notes.len())?;
    }
    let changed = slides.clone();
    plan(
        open,
        move |tx| {
            for id in &slides {
                if let Some(layout) = layout {
                    tx.apply_layout(*id, layout)?;
                }
                if let Some(background) = background {
                    tx.set_background(*id, background.map(Background::Solid))?;
                }
                if let Some(hidden) = hidden {
                    tx.set_hidden(*id, hidden)?;
                }
                if let Some(notes) = &notes {
                    tx.set_notes(*id, notes)?;
                }
            }
            Ok(())
        },
        |after| {
            let slides: Vec<Value> = after
                .slides()
                .iter()
                .enumerate()
                .filter(|(_, slide)| changed.contains(&slide.id))
                .take(MAX_PLACED)
                .map(|(index, slide)| {
                    let mut entry = slide_info(slide, index);
                    if layout.is_some() {
                        entry["shapes"] = slide
                            .shapes
                            .iter()
                            .take(MAX_PLACED)
                            .map(|shape| {
                                let mut entry = placed(after, shape.id);
                                if let Some(placeholder) = shape.placeholder {
                                    entry["placeholder"] =
                                        json!(placeholder_word(placeholder.kind));
                                }
                                entry
                            })
                            .collect();
                    }
                    entry
                })
                .collect();
            json!({ "changed_slides": changed.len(), "slides": slides })
        },
    )
}

/// How what is on a slide goes to a slide of another size: the same scale
/// both ways, so that nothing is stretched, and centred, as the window's
/// 幻灯片大小 does it.
#[derive(Clone, Copy, Debug)]
struct Rescale {
    scale: f64,
    dx: f64,
    dy: f64,
}

impl Rescale {
    fn length(&self, length: i64) -> i64 {
        (length as f64 * self.scale).round() as i64
    }

    /// Scales a shape with its table's columns and rows and its text; text
    /// without a size of its own gets the one its layout gave it, scaled.
    fn shape(&self, shape: &mut Shape, master: &Master) {
        let frame = &mut shape.frame;
        frame.x = (frame.x as f64 * self.scale + self.dx).round() as i64;
        frame.y = (frame.y as f64 * self.scale + self.dy).round() as i64;
        frame.width = self.length(frame.width);
        frame.height = self.length(frame.height);
        let unscaled = (self.scale - 1.0).abs() < 1e-9;
        if unscaled {
            return;
        }
        match &mut shape.kind {
            ShapeKind::Geometry(geometry) => self.text(&mut geometry.text, master),
            ShapeKind::Table(table) => {
                for column in &mut table.columns {
                    *column = self.length(*column).max(1);
                }
                for row in &mut table.rows {
                    row.height = self.length(row.height).max(1);
                    for cell in &mut row.cells {
                        self.text(&mut cell.text, master);
                    }
                }
                (shape.frame.width, shape.frame.height) = table_size(table);
            }
            ShapeKind::Picture(_) => {}
        }
    }

    fn text(&self, text: &mut TextBody, master: &Master) {
        let tenth = |value: f64| ((value * self.scale * 10.0).round() / 10.0) as f32;
        for paragraph in &mut text.paragraphs {
            for run in &mut paragraph.runs {
                let size = run
                    .format
                    .size
                    .map_or(master.size(paragraph.level), f64::from);
                run.format.size = Some(tenth(size).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE));
            }
            for spacing in [
                &mut paragraph.line_spacing,
                &mut paragraph.space_before,
                &mut paragraph.space_after,
            ] {
                if let Some(Spacing::Points(points)) = spacing {
                    *points = tenth(f64::from(*points)).min(1584.0);
                }
            }
        }
    }
}

fn set_slide_size(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    #[derive(Clone, Copy, PartialEq)]
    enum Content {
        Fit,
        Fill,
        Keep,
    }
    let presentation = open.content;
    let named = args.choice(
        "size",
        &[
            ("16:9", SlideSize::WIDESCREEN),
            ("4:3", SlideSize::STANDARD),
            (
                "16:10",
                SlideSize {
                    width: 9_144_000,
                    height: 5_715_000,
                },
            ),
        ],
    )?;
    let side = |name: &str| args.number_in(name, 2.54, 142.24, "centimetres");
    let size = match (named, side("width_cm")?, side("height_cm")?) {
        (Some(size), None, None) => size,
        (None, Some(width), Some(height)) => SlideSize {
            width: emu(width),
            height: emu(height),
        }
        .clamped(),
        _ => {
            return Err(ToolError::new(
                "Give either `size`, or both `width_cm` and `height_cm`.",
            ));
        }
    };
    let content = args
        .choice(
            "content",
            &[
                ("fit", Content::Fit),
                ("fill", Content::Fill),
                ("keep", Content::Keep),
            ],
        )?
        .unwrap_or(Content::Fit);
    let old = presentation.slide_size();
    let mut scaled: Vec<Shape> = Vec::new();
    if content != Content::Keep && size != old {
        let across = size.width as f64 / old.width as f64;
        let down = size.height as f64 / old.height as f64;
        let scale = if content == Content::Fit {
            across.min(down)
        } else {
            across.max(down)
        };
        let rescale = Rescale {
            scale,
            dx: (size.width as f64 - old.width as f64 * scale) / 2.0,
            dy: (size.height as f64 - old.height as f64 * scale) / 2.0,
        };
        for (slide, shape) in presentation.shapes() {
            let mut new = shape.clone();
            rescale.shape(&mut new, &Master::of(slide.layout, shape.placeholder));
            if new != *shape {
                scaled.push(new);
            }
        }
    }
    let answer = json!({
        "slide_size_cm": { "width": cm(size.width), "height": cm(size.height) },
        "scaled_shapes": scaled.len(),
    });
    plan(
        open,
        move |tx| {
            tx.set_slide_size(size)?;
            scaled
                .iter()
                .try_for_each(|shape| tx.update_shape(shape.id, |each| *each = shape.clone()))
        },
        |_| answer,
    )
}

// ----- Footers ---------------------------------------------------------------------

/// A footer at the bottom of PowerPoint's 16:9 master: its kind, index,
/// name, frame and alignment.
type FooterPlace = (
    PlaceholderKind,
    u32,
    &'static str,
    (i64, i64, i64, i64),
    Alignment,
);

const DATE: FooterPlace = (
    PlaceholderKind::Date,
    10,
    "Date Placeholder",
    (838_200, 6_356_350, 2_743_200, 365_125),
    Alignment::Left,
);
const FOOTER: FooterPlace = (
    PlaceholderKind::Footer,
    11,
    "Footer Placeholder",
    (4_038_600, 6_356_350, 4_114_800, 365_125),
    Alignment::Center,
);
const NUMBER: FooterPlace = (
    PlaceholderKind::SlideNumber,
    12,
    "Slide Number Placeholder",
    (8_610_600, 6_356_350, 2_743_200, 365_125),
    Alignment::Right,
);

fn set_slide_footers(args: &Args, open: &OpenPresentation) -> Result<PreparedEdit, ToolError> {
    let presentation = open.content;
    let slides: Vec<SlideId> = match slides_of(args, presentation, "slides")? {
        Some(slides) => slides.iter().map(|slide| slide.id).collect(),
        None => presentation
            .slides()
            .iter()
            .filter(|slide| slide.layout != Layout::Title)
            .map(|slide| slide.id)
            .collect(),
    };
    let line = |name: &str| -> Result<Option<&str>, ToolError> {
        match args.str(name)?.map(str::trim) {
            Some(text) if text.chars().count() > 500 || text.contains(['\n', '\r']) => {
                Err(ToolError::new(format!(
                    "`{name}` must be one line of at most 500 characters."
                )))
            }
            text => Ok(text),
        }
    };
    let number = args.bool("slide_number")?;
    let footer = line("footer")?;
    let date = line("date")?;
    let updates = args.bool("date_updates")?.unwrap_or(false);
    if updates && date.is_none_or(str::is_empty) {
        return Err(ToolError::new(
            "`date_updates` goes with `date`: the date to show, written the way it is to be updated.",
        ));
    }
    if number.is_none() && footer.is_none() && date.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give slide_number, footer or date.",
        ));
    }
    if slides.is_empty() {
        return Err(ToolError::new(
            "There is no slide but title slides. Name them in `slides` to give them footers.",
        ));
    }
    let plain = |text: &str| (!text.is_empty()).then(|| TextRun::new(text));
    // What each footer that changes is to hold; `None` takes it away.
    let mut changes: Vec<(FooterPlace, Option<TextRun>)> = Vec::new();
    if let Some(date) = date {
        let run = plain(date).map(|run| TextRun {
            // The field that writes dates like the one given.
            field: updates.then(|| {
                let field = if date.contains("星期") {
                    "datetime2"
                } else if date.contains('年') {
                    "datetime4"
                } else {
                    "datetime1"
                };
                field.to_owned()
            }),
            ..run
        });
        changes.push((DATE, run));
    }
    if let Some(footer) = footer {
        changes.push((FOOTER, plain(footer)));
    }
    if let Some(number) = number {
        let run = number.then(|| TextRun {
            field: Some("slidenum".into()),
            ..TextRun::new("‹#›")
        });
        changes.push((NUMBER, run));
    }
    let size = presentation.slide_size();
    let answer = json!({ "changed_slides": slides.len() });
    plan(
        open,
        move |tx| {
            for slide in &slides {
                for ((kind, index, name, frame, alignment), run) in &changes {
                    let there: Vec<ShapeId> = tx
                        .presentation()
                        .slide(*slide)
                        .into_iter()
                        .flat_map(|slide| &slide.shapes)
                        .filter(|shape| shape.placeholder.is_some_and(|p| p.kind == *kind))
                        .map(|shape| shape.id)
                        .collect();
                    let Some(run) = run else {
                        there.iter().try_for_each(|id| tx.remove_shape(*id))?;
                        continue;
                    };
                    // The master's 12 point grey.
                    let paragraph = TextParagraph {
                        runs: vec![TextRun {
                            format: RunFormat {
                                size: Some(12.0),
                                color: Some(Color::rgb(0x89, 0x89, 0x89)),
                                ..RunFormat::default()
                            },
                            ..run.clone()
                        }],
                        alignment: Some(*alignment),
                        ..TextParagraph::default()
                    };
                    if let Some(id) = there.first() {
                        tx.set_paragraphs(*id, vec![paragraph])?;
                        continue;
                    }
                    let mut shape = Shape::new(
                        ShapeId(0),
                        *name,
                        size.scale_from_default(*frame),
                        ShapeKind::Geometry(Geometry {
                            text: TextBody {
                                paragraphs: vec![paragraph],
                                ..TextBody::default()
                            },
                            ..Geometry::default()
                        }),
                    );
                    shape.placeholder = Some(Placeholder {
                        kind: *kind,
                        index: *index,
                    });
                    tx.add_shape(*slide, shape)?;
                }
            }
            Ok(())
        },
        |_| answer,
    )
}
