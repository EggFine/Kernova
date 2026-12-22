//! How cells look: their font, colours, number format, alignment and
//! borders, and merging them.

use super::*;
use crate::tools::text::round2;
use kernova_sheet::{BorderKind, BorderLine, Borders, CellStyle, Color, HAlign, VAlign};
use serde_json::Map;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Workbook>] = &[
    Tool {
        name: "format_cells",
        title: "Format cells",
        description: "Changes how cells look, not what they hold: font, colors, number format, alignment, wrapping and borders. Give only what changes. read_cells with formats: true shows the formatting cells have, by the same names.",
        properties: || {
            json!({
                "range": range_input("The cells to format: \"B2:D10\", whole columns \"C:C\", whole rows \"1:1\", or several ranges separated by commas. Of whole rows and columns, the part the sheet uses is formatted."),
                "sheet": sheet_input(),
                "bold": { "type": "boolean" },
                "italic": { "type": "boolean" },
                "underline": { "type": "boolean" },
                "strikethrough": { "type": "boolean" },
                "font": { "type": "string", "description": "Font name, such as \"等线\", or \"\" for the default." },
                "font_size": { "type": "number", "minimum": 0, "maximum": 409, "description": "Font size in points, or 0 for the default, 11." },
                "color": { "type": "string", "description": "Text color as \"#RRGGBB\", or \"\" for black." },
                "fill": { "type": "string", "description": "Background color as \"#RRGGBB\", or \"\" for none." },
                "number_format": {
                    "type": "string",
                    "description": "An Excel number format code (数字格式): \"#,##0.00\", \"0%\", \"¥#,##0.00\", \"yyyy-mm-dd\", \"yyyy\\\"年\\\"m\\\"月\\\"\", \"@\" for text, or \"General\" for none. It changes how numbers and dates show, not the numbers.",
                },
                "horizontal_align": {
                    "type": "string",
                    "enum": ["general", "left", "center", "right", "justify", "fill", "center_across"],
                    "description": "\"general\" puts text left and numbers right.",
                },
                "vertical_align": { "type": "string", "enum": ["top", "center", "bottom"] },
                "wrap": { "type": "boolean", "description": "Wrap text at the cell's width (自动换行)." },
                "borders": {
                    "type": "array",
                    "items": {
                        "type": "string",
                        "enum": ["all", "outside", "inside", "top", "bottom", "left", "right"],
                    },
                    "minItems": 1,
                    "description": "The lines to draw: \"all\" around every cell, \"outside\" around each range, \"inside\" between its cells, or single edges of the range.",
                },
                "border_style": {
                    "type": "string",
                    "enum": ["thin", "medium", "thick", "dashed", "dotted", "double", "none"],
                    "description": "What the lines in `borders` look like; \"none\" takes them away. Defaults to \"thin\".",
                },
                "border_color": { "type": "string", "description": "Color of the lines in `borders` as \"#RRGGBB\". Defaults to black." },
            })
        },
        required: &["range"],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(format_cells),
    },
    Tool {
        name: "merge_cells",
        title: "Merge cells",
        description: "Merges the cells of a range into one, or takes merged cells apart. Only the content of a range's top left cell is kept, so a merge that would lose any is refused unless discard is true. Sorting does not work on merged cells.",
        properties: || {
            json!({
                "range": range_input("The cells to merge, such as \"A1:D1\"; with \"unmerge\", every merge that reaches into them is taken apart. Several ranges are separated by commas and merged one by one."),
                "sheet": sheet_input(),
                "action": {
                    "type": "string",
                    "enum": ["merge", "merge_each_row", "unmerge"],
                    "description": "\"merge\" (the default) makes one cell of each range, \"merge_each_row\" one of each of its rows (跨越合并).",
                },
                "center": { "type": "boolean", "description": "Also center the merged cells (合并后居中). Defaults to false." },
                "discard": { "type": "boolean", "description": "Merge even if cells other than the top left one hold something, and drop that. Defaults to false." },
            })
        },
        required: &["range"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(merge_cells),
    },
];

/// The names an agent uses for how text sits across a cell.
const H_ALIGNS: &[(&str, HAlign)] = &[
    ("general", HAlign::General),
    ("left", HAlign::Left),
    ("center", HAlign::Center),
    ("right", HAlign::Right),
    ("justify", HAlign::Justify),
    ("fill", HAlign::Fill),
    ("center_across", HAlign::CenterAcross),
];
const V_ALIGNS: &[(&str, VAlign)] = &[
    ("top", VAlign::Top),
    ("center", VAlign::Center),
    ("bottom", VAlign::Bottom),
];
const LINES: &[(&str, Option<BorderKind>)] = &[
    ("thin", Some(BorderKind::Thin)),
    ("medium", Some(BorderKind::Medium)),
    ("thick", Some(BorderKind::Thick)),
    ("dashed", Some(BorderKind::Dashed)),
    ("dotted", Some(BorderKind::Dotted)),
    ("double", Some(BorderKind::Double)),
    ("none", None),
];

/// Changes to a cell's style; `None` leaves a property alone.
#[derive(Clone, Debug, Default, PartialEq)]
struct StyleChange {
    number_format: Option<String>,
    font: Option<Option<String>>,
    font_size: Option<Option<f32>>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    color: Option<Option<Color>>,
    fill: Option<Option<Color>>,
    h_align: Option<HAlign>,
    v_align: Option<VAlign>,
    wrap: Option<bool>,
}

impl StyleChange {
    fn from_args(args: &Args) -> Result<Self, ToolError> {
        let number_format = args.str("number_format")?.map(str::trim);
        if let Some(code) = number_format
            && (code.chars().count() > 255 || code.contains(char::is_control))
        {
            return Err(ToolError::new(
                "`number_format` must be one line of at most 255 characters, such as \"#,##0.00\".",
            ));
        }
        let font = args.str("font")?.map(str::trim);
        if font.is_some_and(|font| font.chars().count() > 100 || font.contains(char::is_control)) {
            return Err(ToolError::new("`font` must be the name of one font."));
        }
        let font_size = match args.number("font_size")? {
            None => None,
            Some(0.0) => Some(None),
            Some(size) if (1.0..=409.0).contains(&size) => Some(Some(size as f32)),
            Some(_) => {
                return Err(ToolError::new(
                    "`font_size` must be from 1 to 409 points, or 0 for the default size.",
                ));
            }
        };
        Ok(StyleChange {
            number_format: number_format.map(str::to_owned),
            font: font.map(|font| (!font.is_empty()).then(|| font.to_owned())),
            font_size,
            bold: args.bool("bold")?,
            italic: args.bool("italic")?,
            underline: args.bool("underline")?,
            strike: args.bool("strikethrough")?,
            color: args.color("color")?,
            fill: args.color("fill")?,
            h_align: args.choice("horizontal_align", H_ALIGNS)?,
            v_align: args.choice("vertical_align", V_ALIGNS)?,
            wrap: args.bool("wrap")?,
        })
    }

    fn apply(&self, style: &mut CellStyle) {
        if let Some(code) = &self.number_format {
            *style = std::mem::take(style).with_format(code);
        }
        if let Some(font) = &self.font {
            style.font.clone_from(font);
        }
        if let Some(size) = self.font_size {
            style.font_size = size;
        }
        for (change, property) in [
            (self.bold, &mut style.bold),
            (self.italic, &mut style.italic),
            (self.underline, &mut style.underline),
            (self.strike, &mut style.strike),
            (self.wrap, &mut style.wrap),
        ] {
            if let Some(value) = change {
                *property = value;
            }
        }
        if let Some(color) = self.color {
            style.color = color;
        }
        if let Some(fill) = self.fill {
            style.fill = fill;
        }
        if let Some(align) = self.h_align {
            style.h_align = align;
        }
        if let Some(align) = self.v_align {
            style.v_align = align;
        }
    }
}

/// Which lines of a range to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sides {
    top: bool,
    bottom: bool,
    left: bool,
    right: bool,
    inside: bool,
}

impl Sides {
    fn from_args(args: &Args) -> Result<Option<Self>, ToolError> {
        let Some(names) = args.str_list("borders")? else {
            return Ok(None);
        };
        let mut sides = Sides::default();
        for name in names {
            match name {
                "top" => sides.top = true,
                "bottom" => sides.bottom = true,
                "left" => sides.left = true,
                "right" => sides.right = true,
                "inside" => sides.inside = true,
                "all" | "outside" => {
                    sides = Sides {
                        top: true,
                        bottom: true,
                        left: true,
                        right: true,
                        inside: sides.inside || name == "all",
                    }
                }
                other => {
                    return Err(ToolError::new(format!(
                        "Unknown border {other:?}; `borders` lists \"all\", \"outside\", \"inside\", \"top\", \"bottom\", \"left\" or \"right\"."
                    )));
                }
            }
        }
        if sides == Sides::default() {
            return Err(ToolError::new(
                "`borders` must list at least one of \"all\", \"outside\", \"inside\", \"top\", \"bottom\", \"left\" and \"right\".",
            ));
        }
        Ok(Some(sides))
    }

    /// Draws `line` at the sides of the cell `at` that are among these,
    /// in a range.
    fn draw(self, borders: &mut Borders, at: CellRef, range: CellRange, line: Option<BorderLine>) {
        let edge = |at_edge: bool, outside: bool| if at_edge { outside } else { self.inside };
        if edge(at.row == range.start.row, self.top) {
            borders.top = line;
        }
        if edge(at.row == range.end.row, self.bottom) {
            borders.bottom = line;
        }
        if edge(at.col == range.start.col, self.left) {
            borders.left = line;
        }
        if edge(at.col == range.end.col, self.right) {
            borders.right = line;
        }
    }
}

fn format_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let (sheet, ranges) = ranges_of(args, open)?;
    let change = StyleChange::from_args(args)?;
    let sides = Sides::from_args(args)?;
    let line_kind = args.choice("border_style", LINES)?;
    let line_color = args.color("border_color")?.flatten();
    if sides.is_none() && (line_kind.is_some() || line_color.is_some()) {
        return Err(ToolError::new(
            "Say in `borders` which lines to draw, such as [\"all\"].",
        ));
    }
    if change == StyleChange::default() && sides.is_none() {
        return Err(ToolError::new(
            "Nothing to change: give a font, color, fill, number_format, alignment, wrap or borders.",
        ));
    }
    let line = line_kind
        .unwrap_or(Some(BorderKind::Thin))
        .map(|kind| BorderLine {
            kind,
            color: line_color,
        });
    let ranges = ranges
        .into_iter()
        .map(|range| workable(open.content, sheet, range))
        .collect::<Result<Vec<_>, _>>()?;
    check_count(ranges.iter().map(CellRange::len).sum())?;
    let id = sheet.id();
    let formatted: Vec<String> = ranges.iter().map(CellRange::to_string).collect();
    // With a new number format, how it shows a number says most.
    let example = change.number_format.as_ref().and_then(|_| {
        ranges.iter().find_map(|range| {
            sheet
                .cells()
                .find(|(at, cell)| {
                    range.contains(*at) && matches!(cell.computed(), CellValue::Number(_))
                })
                .map(|(at, _)| at)
        })
    });
    let mut answer = json!({ "sheet": sheet.name(), "formatted": formatted });
    plan(
        open,
        move |tx| {
            for range in &ranges {
                if change != StyleChange::default() {
                    tx.update_style(id, *range, |style| change.apply(style))?;
                }
                if let Some(sides) = sides {
                    // The cells whose edges differ, each kind of them once.
                    for part in edges(*range) {
                        tx.update_style(id, part, |style| {
                            sides.draw(&mut style.borders, part.start, *range, line)
                        })?;
                    }
                }
            }
            Ok(())
        },
        |after| {
            if let Some(at) = example {
                answer["example"] =
                    json!({ "cell": at.to_string(), "shows": short(&after.display(id, at)) });
            }
            answer
        },
    )
}

/// A range in parts whose cells lie alike to its edges: its corners, the
/// rest of its first and last rows and columns, and its middle.
fn edges(range: CellRange) -> Vec<CellRange> {
    let thirds = |start: u32, end: u32| -> Vec<(u32, u32)> {
        let mut parts = vec![(start, start)];
        if end > start + 1 {
            parts.push((start + 1, end - 1));
        }
        if end > start {
            parts.push((end, end));
        }
        parts
    };
    let columns = thirds(range.start.col, range.end.col);
    thirds(range.start.row, range.end.row)
        .into_iter()
        .flat_map(|(top, bottom)| {
            columns.iter().map(move |(left, right)| CellRange {
                start: CellRef::new(top, *left),
                end: CellRef::new(bottom, *right),
            })
        })
        .collect()
}

fn merge_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    #[derive(Clone, Copy, PartialEq)]
    enum Action {
        Merge,
        EachRow,
        Unmerge,
    }
    let (sheet, ranges) = ranges_of(args, open)?;
    let action = args
        .choice(
            "action",
            &[
                ("merge", Action::Merge),
                ("merge_each_row", Action::EachRow),
                ("unmerge", Action::Unmerge),
            ],
        )?
        .unwrap_or(Action::Merge);
    let center = args.bool("center")?.unwrap_or(false);
    let discard = args.bool("discard")?.unwrap_or(false);
    let id = sheet.id();
    if action == Action::Unmerge {
        if center || discard {
            return Err(ToolError::new(
                "`center` and `discard` are for merging, not for \"unmerge\".",
            ));
        }
        let merges: Vec<String> = sheet
            .props()
            .merges
            .iter()
            .filter(|merge| ranges.iter().any(|range| range.intersects(merge)))
            .map(CellRange::to_string)
            .collect();
        if merges.is_empty() {
            return Err(ToolError::new("There are no merged cells there."));
        }
        let mut answer = json!({ "sheet": sheet.name(), "unmerged_total": merges.len() });
        answer["unmerged"] = json!(merges.iter().take(MAX_RESULTS).collect::<Vec<_>>());
        return plan(
            open,
            move |tx| ranges.iter().try_for_each(|range| tx.unmerge(id, *range)),
            |_| answer,
        );
    }
    let mut areas = Vec::new();
    for range in ranges {
        let range = workable(open.content, sheet, range)?;
        if action == Action::EachRow {
            if range.rows() > MAX_LINES {
                return Err(ToolError::new(format!(
                    "Merge at most {MAX_LINES} rows at once."
                )));
            }
            areas.extend((range.start.row..=range.end.row).map(|row| CellRange {
                start: CellRef::new(row, range.start.col),
                end: CellRef::new(row, range.end.col),
            }));
        } else {
            areas.push(range);
        }
    }
    if areas.iter().any(|area| area.len() < 2) {
        return Err(ToolError::new(
            "A merge takes at least two cells side by side, such as \"A1:D1\".",
        ));
    }
    if areas.len() > MAX_LINES as usize {
        return Err(ToolError::new(format!(
            "Merge at most {MAX_LINES} ranges at once."
        )));
    }
    for (index, area) in areas.iter().enumerate() {
        if let Some(other) = areas[..index].iter().find(|other| other.intersects(area)) {
            return Err(ToolError::new(format!(
                "{other} and {area} overlap; a cell can be in one merge only."
            )));
        }
    }
    let around = areas
        .iter()
        .copied()
        .reduce(CellRange::around)
        .expect("there is a range to merge");
    let lost: Vec<String> = sheet
        .cells()
        .filter(|(at, _)| {
            around.contains(*at)
                && is_filled(sheet, *at)
                && areas
                    .iter()
                    .any(|area| area.contains(*at) && *at != area.start)
        })
        .map(|(at, _)| at.to_string())
        .collect();
    if !lost.is_empty() && !discard {
        let some = lost[..lost.len().min(10)].join(", ");
        return Err(ToolError::new(format!(
            "The merge would lose what {} cells hold ({some}{}): only a range's top left cell keeps its content. Move it first, or pass discard: true.",
            lost.len(),
            if lost.len() > 10 { ", …" } else { "" }
        )));
    }
    let mut answer = json!({
        "sheet": sheet.name(),
        "merged_total": areas.len(),
        "merged": areas
            .iter()
            .take(MAX_RESULTS)
            .map(CellRange::to_string)
            .collect::<Vec<_>>(),
    });
    if !lost.is_empty() {
        answer["emptied_cells"] = json!(lost.len());
    }
    plan(
        open,
        move |tx| {
            for area in &areas {
                tx.merge(id, *area)?;
                if center {
                    tx.update_style(id, CellRange::cell(area.start), |style| {
                        style.h_align = HAlign::Center
                    })?;
                }
            }
            Ok(())
        },
        |_| answer,
    )
}

/// A style by the names `format_cells` takes, what is as in a new cell
/// left out.
pub(super) fn format_info(style: &CellStyle) -> Map<String, Value> {
    let mut info = Map::new();
    if let Some(code) = &style.number_format {
        info.insert("number_format".into(), json!(code));
    }
    if let Some(font) = &style.font {
        info.insert("font".into(), json!(font));
    }
    if let Some(size) = style.font_size {
        info.insert("font_size".into(), json!(round2(size)));
    }
    for (name, on) in [
        ("bold", style.bold),
        ("italic", style.italic),
        ("underline", style.underline),
        ("strikethrough", style.strike),
        ("wrap", style.wrap),
    ] {
        if on {
            info.insert(name.into(), json!(true));
        }
    }
    for (name, color) in [("color", style.color), ("fill", style.fill)] {
        if let Some(color) = color {
            info.insert(name.into(), json!(color));
        }
    }
    if style.h_align != HAlign::default() {
        info.insert(
            "horizontal_align".into(),
            json!(word(H_ALIGNS, &style.h_align)),
        );
    }
    if style.v_align != VAlign::default() {
        info.insert(
            "vertical_align".into(),
            json!(word(V_ALIGNS, &style.v_align)),
        );
    }
    let borders = &style.borders;
    if !borders.is_none() {
        let line = |line: &BorderLine| {
            let mut entry = json!({ "style": word(LINES, &Some(line.kind)) });
            if let Some(color) = line.color {
                entry["color"] = json!(color);
            }
            entry
        };
        let sides = [
            ("top", &borders.top),
            ("bottom", &borders.bottom),
            ("left", &borders.left),
            ("right", &borders.right),
        ];
        let lines: Map<String, Value> = if sides.iter().all(|(_, side)| *side == &borders.top) {
            std::iter::once((
                "all_sides".to_owned(),
                json!(borders.top.as_ref().map(line)),
            ))
            .collect()
        } else {
            sides
                .into_iter()
                .filter_map(|(name, side)| Some((name.to_owned(), line(side.as_ref()?))))
                .collect()
        };
        info.insert("cell_borders".into(), Value::Object(lines));
    }
    info
}

/// The word an agent uses for a choice.
pub(super) fn word<T: PartialEq>(choices: &[(&'static str, T)], choice: &T) -> &'static str {
    choices
        .iter()
        .find(|(_, each)| each == choice)
        .map_or("", |(word, _)| word)
}
