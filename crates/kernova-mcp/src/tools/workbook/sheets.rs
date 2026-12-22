//! Sheets as wholes: adding, renaming, ordering, copying and deleting
//! them, how each shows on screen and how it prints.

use super::format::word;
use super::*;
use kernova_sheet::formula::{Expr, parse};
use kernova_sheet::{PageScale, PageSetup, Paper, is_valid_sheet_name};

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Workbook>] = &[
    Tool {
        name: "edit_sheets",
        title: "Change sheets",
        description: "Adds, renames, moves, copies, deletes, hides or shows a sheet, colors its tab, or makes it the sheet shown. Formulas follow a renamed sheet; those that referred to a deleted one become #REF! and are listed under new_errors. A copy holds all the sheet does, its formulas working on the copy. Returns the sheets in the order of their tabs.",
        properties: || {
            json!({
                "action": {
                    "type": "string",
                    "enum": ["add", "rename", "move", "copy", "delete", "hide", "show", "set_tab_color", "activate"],
                    "description": "\"activate\" makes the sheet the one that is shown when the file opens.",
                },
                "sheet": sheet_input(),
                "name": { "type": "string", "description": "The name of the added or copied sheet, or the new name: 1 to 31 characters, none of : \\ / ? * [ ]. A name is made up for an added or copied sheet without one." },
                "position": { "type": "integer", "minimum": 1, "description": "add, copy, move: the place among the tabs, 1 the first. An added sheet goes last without one, a copy after the sheet." },
                "color": { "type": "string", "description": "set_tab_color: \"#RRGGBB\", or \"\" for none." },
            })
        },
        required: &["action"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(edit_sheets),
    },
    Tool {
        name: "set_sheet_view",
        title: "Freeze panes and set the view",
        description: "Sets how a sheet shows on screen: the rows and columns that stay in place when it scrolls (冻结窗格), gridlines, row and column headings, and zoom. Give only what changes.",
        properties: || {
            json!({
                "sheet": sheet_input(),
                "frozen_rows": { "type": "integer", "minimum": 0, "description": "How many rows at the top stay in place: 1 for a heading row, 0 for none." },
                "frozen_columns": { "type": "integer", "minimum": 0, "description": "How many columns at the left stay in place, 0 for none." },
                "gridlines": { "type": "boolean", "description": "Show the lines between cells (网格线)." },
                "headings": { "type": "boolean", "description": "Show the row numbers and column letters (标题)." },
                "zoom_percent": { "type": "integer", "minimum": 10, "maximum": 400 },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_sheet_view),
    },
    Tool {
        name: "set_sheet_page_setup",
        title: "Set up how a sheet prints",
        description: "Sets how a sheet prints and exports as PDF: paper, orientation, scale, print area and gridlines (页面设置). Give only what changes.",
        properties: || {
            json!({
                "sheet": sheet_input(),
                "paper": { "type": "string", "enum": ["A4", "A3", "A5", "B5", "Letter", "Legal"], "description": "B5 is the JIS size, 18.2 × 25.7 cm." },
                "orientation": { "type": "string", "enum": ["portrait", "landscape"] },
                "scale_percent": { "type": "integer", "minimum": 10, "maximum": 400, "description": "Print at this percentage of its size." },
                "fit_pages_wide": { "type": "integer", "minimum": 0, "maximum": 1000, "description": "Shrink the sheet to so many pages across, 0 for as many as it takes. In place of scale_percent." },
                "fit_pages_tall": { "type": "integer", "minimum": 0, "maximum": 1000, "description": "Shrink the sheet to so many pages down, 0 for as many as it takes. In place of scale_percent." },
                "print_area": range_input("The one range to print, such as \"A1:F40\", or \"\" for all the sheet uses."),
                "print_gridlines": { "type": "boolean", "description": "Print the lines between cells." },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_sheet_page_setup),
    },
];

/// The most sheets a workbook is given by adding and copying.
const MAX_SHEETS: usize = 1_000;

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Add,
    Rename,
    Move,
    Copy,
    Delete,
    Hide,
    Show,
    TabColor,
    Activate,
}

fn edit_sheets(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let workbook = open.content;
    let action = args
        .choice(
            "action",
            &[
                ("add", Action::Add),
                ("rename", Action::Rename),
                ("move", Action::Move),
                ("copy", Action::Copy),
                ("delete", Action::Delete),
                ("hide", Action::Hide),
                ("show", Action::Show),
                ("set_tab_color", Action::TabColor),
                ("activate", Action::Activate),
            ],
        )?
        .ok_or_else(|| ToolError::new("`action` is required."))?;
    let takes = |name: &str, actions: &[Action]| -> Result<(), ToolError> {
        if args.get(name).is_some() && !actions.contains(&action) {
            return Err(ToolError::new(format!(
                "`{name}` does not go with this action."
            )));
        }
        Ok(())
    };
    takes("name", &[Action::Add, Action::Rename, Action::Copy])?;
    takes("position", &[Action::Add, Action::Copy, Action::Move])?;
    takes("color", &[Action::TabColor])?;
    // What the other actions work on is not left to a guess: the user may
    // be looking at any sheet.
    if args.str("sheet")?.is_none() && action != Action::Add {
        return Err(ToolError::new(
            "`sheet` is required: the sheet's name or id.",
        ));
    }
    let count = workbook.sheets().len();
    let adds = matches!(action, Action::Add | Action::Copy);
    if adds && count >= MAX_SHEETS {
        return Err(ToolError::new(format!(
            "The workbook has {count} sheets already, as many as these tools make."
        )));
    }
    let position = args
        .integer("position", 1, (count + usize::from(adds)) as u64)?
        .map(|position| position as usize - 1);
    let name = args.str("name")?;
    let sheet = sheet_of(args, open, "sheet")?;
    let id = sheet.id();
    if let Some(name) = name {
        if !is_valid_sheet_name(name) {
            return Err(ToolError::new(bad_sheet_name(name)));
        }
        if let Some(same) = workbook.sheet_by_name(name)
            && (action != Action::Rename || same.id() != id)
        {
            return Err(ToolError::new(format!(
                "The workbook already has a sheet called {:?}. Pick another name.",
                same.name()
            )));
        }
    }
    let visible = workbook.sheets().iter().filter(|s| !s.hidden()).count();
    if matches!(action, Action::Delete | Action::Hide) && !sheet.hidden() && visible == 1 {
        return Err(ToolError::new(format!(
            "{:?} is the only sheet shown, and a workbook keeps one. Add or show another first.",
            sheet.name()
        )));
    }
    match action {
        Action::Add => {
            if args.str("sheet")?.is_some() {
                return Err(ToolError::new(
                    "Give the added sheet's name in `name` and its place in `position`; `sheet` is for sheets that exist.",
                ));
            }
            let name = name.map(str::to_owned);
            plan(
                open,
                move |tx| tx.add_sheet(name.as_deref(), position).map(|_| ()),
                |after| sheets_after(workbook, after),
            )
        }
        Action::Rename => {
            let name = name
                .ok_or_else(|| ToolError::new("`name` is required: the sheet's new name."))?
                .to_owned();
            plan(
                open,
                move |tx| tx.rename_sheet(id, &name),
                |after| sheets_after(workbook, after),
            )
        }
        Action::Move => {
            let position = position.ok_or_else(|| {
                ToolError::new("`position` is required: the sheet's new place, from 1.")
            })?;
            plan(
                open,
                move |tx| tx.move_sheet(id, position),
                |after| sheets_after(workbook, after),
            )
        }
        Action::Copy => {
            let name = match name {
                Some(name) => name.to_owned(),
                None => copy_name(workbook, sheet.name()),
            };
            let index = workbook.sheet_index(id).unwrap_or(0);
            let position = position.unwrap_or(index + 1);
            let heights = sheet.props().rows.len();
            plan(
                open,
                move |tx| copy_sheet(tx, id, &name, position),
                |after| {
                    let mut answer = sheets_after(workbook, after);
                    if heights > MAX_LINES as usize {
                        answer["note"] = json!(format!(
                            "The copy's rows have the usual height: the sheet has {heights} rows of another, more than can be copied."
                        ));
                    }
                    answer
                },
            )
        }
        Action::Delete => plan(
            open,
            move |tx| tx.delete_sheet(id),
            |after| sheets_after(workbook, after),
        ),
        Action::Hide | Action::Show => plan(
            open,
            move |tx| tx.set_sheet_hidden(id, action == Action::Hide),
            |after| sheets_after(workbook, after),
        ),
        Action::TabColor => {
            let color = args.color("color")?.ok_or_else(|| {
                ToolError::new("`color` is required: \"#RRGGBB\", or \"\" for none.")
            })?;
            plan(
                open,
                move |tx| tx.set_tab_color(id, color),
                |after| sheets_after(workbook, after),
            )
        }
        Action::Activate => {
            if sheet.hidden() {
                return Err(ToolError::new(format!(
                    "{:?} is hidden. Use the action \"show\" first.",
                    sheet.name()
                )));
            }
            plan(
                open,
                move |tx| tx.set_active(id),
                |after| sheets_after(workbook, after),
            )
        }
    }
}

/// The sheets after an edit, those it added marked: the first
/// [`MAX_LISTED`] of them, and any added.
fn sheets_after(before: &Workbook, after: &Workbook) -> Value {
    let count = after.sheets().len();
    let sheets: Vec<Value> = after
        .sheets()
        .iter()
        .enumerate()
        .filter(|(index, sheet)| *index < MAX_LISTED || before.sheet(sheet.id()).is_none())
        .map(|(_, sheet)| {
            let mut entry = json!({ "id": sheet.id().to_string(), "name": sheet.name() });
            if sheet.hidden() {
                entry["hidden"] = json!(true);
            }
            if before.sheet(sheet.id()).is_none() {
                entry["added"] = json!(true);
            }
            entry
        })
        .collect();
    let mut answer = json!({ "sheets": sheets });
    if count > MAX_LISTED {
        answer["sheets_total"] = json!(count);
    }
    answer
}

/// The name Excel gives a copy: `销售 (2)`.
fn copy_name(workbook: &Workbook, name: &str) -> String {
    (2..)
        .map(|number| {
            let suffix = format!(" ({number})");
            let keep = 31 - suffix.chars().count();
            name.chars().take(keep).collect::<String>() + &suffix
        })
        .find(|name| workbook.sheet_by_name(name).is_none())
        .expect("some number is free")
}

/// Adds a sheet with all that `from` holds.
fn copy_sheet(
    tx: &mut Tx<'_>,
    from: SheetId,
    name: &str,
    position: usize,
) -> Result<(), EditError> {
    let source = tx
        .workbook()
        .sheet(from)
        .ok_or(EditError::SheetNotFound(from))?
        .clone();
    let id = tx.add_sheet(Some(name), Some(position))?;
    for (at, cell) in source.cells() {
        let mut cell = cell.clone();
        if let CellContent::Formula { text, .. } = &mut cell.content
            && let Some(own) = on_copy(text, source.name(), name)
        {
            *text = own;
        }
        tx.set_cell(id, at, cell)?;
    }
    let props = source.props();
    for merge in &props.merges {
        tx.merge(id, *merge)?;
    }
    for (col, width) in &props.columns {
        tx.set_column_width(id, *col, Some(*width))?;
    }
    if props.rows.len() <= MAX_LINES as usize {
        for (row, height) in &props.rows {
            tx.set_row_height(id, *row, Some(*height))?;
        }
    }
    tx.freeze(id, props.frozen)?;
    tx.set_tab_color(id, props.tab_color)?;
    tx.set_page_setup(id, props.page.clone())?;
    tx.set_sheet_view(id, !props.gridlines_hidden, !props.headings_hidden)?;
    tx.set_sheet_zoom(id, props.zoom)?;
    if let Some(filter) = &props.filter {
        tx.set_auto_filter(id, Some(filter.range))?;
        for (col, condition) in &filter.columns {
            tx.filter_column(id, *col, Some(condition.clone()))?;
        }
    }
    Ok(())
}

/// A copied sheet's formula with its references to the sheet itself, by
/// name, on the copy; `None` if it has none.
fn on_copy(formula: &str, old: &str, new: &str) -> Option<String> {
    if !formula.contains('!') {
        return None;
    }
    let mut formula: Expr = parse(formula).ok()?;
    let mut changed = false;
    formula.map_refs(&mut |reference| {
        let mut reference = reference.clone();
        if let Some(sheet) = &mut reference.sheet
            && kernova_sheet::same_sheet_name(sheet, old)
        {
            *sheet = new.to_owned();
            changed = true;
        }
        Some(reference)
    });
    changed.then(|| formula.to_text())
}

fn set_sheet_view(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let sheet = sheet_of(args, open, "sheet")?;
    let props = sheet.props();
    let rows = args.integer("frozen_rows", 0, u64::from(MAX_ROWS) - 1)?;
    let columns = args.integer("frozen_columns", 0, u64::from(MAX_COLS) - 1)?;
    let gridlines = args.bool("gridlines")?;
    let headings = args.bool("headings")?;
    let zoom = args
        .integer("zoom_percent", 10, 400)?
        .map(|zoom| zoom as u16);
    if rows.is_none()
        && columns.is_none()
        && gridlines.is_none()
        && headings.is_none()
        && zoom.is_none()
    {
        return Err(ToolError::new(
            "Nothing to change: give frozen_rows, frozen_columns, gridlines, headings or zoom_percent.",
        ));
    }
    let id = sheet.id();
    let was = props.frozen.unwrap_or(CellRef::new(0, 0));
    let frozen = CellRef::new(
        rows.map_or(was.row, |rows| rows as u32),
        columns.map_or(was.col, |columns| columns as u32),
    );
    let gridlines = gridlines.unwrap_or(!props.gridlines_hidden);
    let headings = headings.unwrap_or(!props.headings_hidden);
    let answer = json!({
        "sheet": sheet.name(),
        "frozen_rows": frozen.row,
        "frozen_columns": frozen.col,
        "gridlines": gridlines,
        "headings": headings,
        "zoom_percent": zoom.or(props.zoom).unwrap_or(100),
    });
    plan(
        open,
        move |tx| {
            tx.freeze(id, Some(frozen))?;
            tx.set_sheet_view(id, gridlines, headings)?;
            if zoom.is_some() {
                tx.set_sheet_zoom(id, zoom)?;
            }
            Ok(())
        },
        |_| answer,
    )
}

const PAPERS: &[(&str, Paper)] = &[
    ("A4", Paper::A4),
    ("A3", Paper::A3),
    ("A5", Paper::A5),
    ("B5", Paper::B5),
    ("Letter", Paper::Letter),
    ("Legal", Paper::Legal),
];

fn set_sheet_page_setup(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let sheet = sheet_of(args, open, "sheet")?;
    let mut page = sheet.props().page.clone();
    let mut given = false;
    if let Some(paper) = args.choice("paper", PAPERS)? {
        page.paper = paper;
        given = true;
    }
    if let Some(landscape) =
        args.choice("orientation", &[("portrait", false), ("landscape", true)])?
    {
        page.landscape = landscape;
        given = true;
    }
    let percent = args.integer("scale_percent", 10, 400)?;
    let wide = args.integer("fit_pages_wide", 0, 1000)?;
    let tall = args.integer("fit_pages_tall", 0, 1000)?;
    match (percent, wide.or(tall)) {
        (Some(_), Some(_)) => {
            return Err(ToolError::new(
                "Give either `scale_percent`, or `fit_pages_wide` and `fit_pages_tall`.",
            ));
        }
        (Some(percent), None) => {
            page.scale = PageScale::Percent(percent as u16);
            given = true;
        }
        (None, Some(_)) => {
            let (old_wide, old_tall) = match page.scale {
                PageScale::FitTo { wide, tall } => (wide, tall),
                PageScale::Percent(_) => (0, 0),
            };
            let wide = wide.map_or(old_wide, |wide| wide as u32);
            let tall = tall.map_or(old_tall, |tall| tall as u32);
            page.scale = if wide == 0 && tall == 0 {
                PageScale::Percent(100)
            } else {
                PageScale::FitTo { wide, tall }
            };
            given = true;
        }
        (None, None) => {}
    }
    match args.str("print_area")? {
        None => {}
        Some("") => {
            page.print_area = None;
            given = true;
        }
        Some(written) => {
            let (on, area) = cells_written(open.content, sheet, written)?;
            if on.id() != sheet.id() {
                return Err(ToolError::new(format!(
                    "The print area must be on the sheet it is for, {:?}.",
                    sheet.name()
                )));
            }
            page.print_area = Some(area);
            given = true;
        }
    }
    if let Some(gridlines) = args.bool("print_gridlines")? {
        page.gridlines = gridlines;
        given = true;
    }
    if !given {
        return Err(ToolError::new(
            "Nothing to change: give paper, orientation, scale_percent, fit_pages_wide, fit_pages_tall, print_area or print_gridlines.",
        ));
    }
    let id = sheet.id();
    let mut answer = page_info(&page);
    answer["sheet"] = json!(sheet.name());
    plan(
        open,
        move |tx| tx.set_page_setup(id, page.clone()),
        |_| answer,
    )
}

/// How a sheet prints, by the names `set_sheet_page_setup` takes.
pub(super) fn page_info(page: &PageSetup) -> Value {
    let mut info = json!({
        "paper": word(PAPERS, &page.paper),
        "orientation": if page.landscape { "landscape" } else { "portrait" },
        "print_area": page.print_area.map(|area| area.to_string()),
        "print_gridlines": page.gridlines,
    });
    match page.scale {
        PageScale::Percent(percent) => info["scale_percent"] = json!(percent),
        PageScale::FitTo { wide, tall } => {
            info["fit_pages_wide"] = json!(wide);
            info["fit_pages_tall"] = json!(tall);
        }
    }
    info
}
