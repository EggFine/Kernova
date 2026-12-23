//! Working on data: sorting it, filtering it and naming it.

use super::*;
use kernova_sheet::formula::{Area, parse};
use kernova_sheet::{
    ColumnFilter, Condition, FilterOp, SortKey, SortOptions, column_name, is_valid_name,
    parse_column,
};
use std::collections::BTreeSet;

/// The tools of this file.
pub(super) const TOOLS: &[Tool<Workbook>] = &[
    Tool {
        name: "sort_cells",
        title: "Sort cells",
        description: "Sorts the rows of a range by one or more of its columns, whole rows of the range moving together with their formats. Numbers come before text, and empty cells come last. Give the whole table, or its cells are torn apart: data beside the range stays where it is.",
        properties: || {
            json!({
                "range": range_input("The table to sort, such as \"A1:F200\"."),
                "sheet": sheet_input(),
                "keys": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "by": { "type": "string", "description": "A column's letter, such as \"B\"; with by_row, a row's number." },
                            "descending": { "type": "boolean", "description": "Largest first. Defaults to false." },
                        },
                        "required": ["by"],
                        "additionalProperties": false,
                    },
                    "minItems": 1,
                    "description": "What to sort by, first things first; each later one orders what the ones before leave equal.",
                },
                "header": { "type": "boolean", "description": "Whether the range's first row is headings, which stay on top." },
                "case_sensitive": { "type": "boolean", "description": "Put lower case before upper case where the letters are the same. Defaults to false." },
                "by_row": { "type": "boolean", "description": "Sort the range's columns by rows instead, `header` then meaning its first column. Defaults to false." },
            })
        },
        required: &["range", "keys", "header"],
        hints: Hints::DESTRUCTIVE,
        reach: Reach::OpenFile,
        run: Run::Edit(sort_cells),
    },
    Tool {
        name: "set_filter",
        title: "Filter rows",
        description: "Shows only the rows of a table that meet conditions on its columns (筛选); the others are hidden, not deleted. A sheet has one filter. \"set\" adds conditions to those there are, starting the filter if `range` is given or there is none yet. Returns how many rows are left showing.",
        properties: || {
            json!({
                "action": {
                    "type": "string",
                    "enum": ["set", "clear", "reapply", "remove"],
                    "description": "\"set\" is the default. \"clear\" takes every condition off and shows all rows, \"reapply\" tests the rows again after cells changed, \"remove\" takes the filter itself away.",
                },
                "range": range_input("The table, its first row the headings, such as \"A1:F200\". Omit for the filter the sheet has."),
                "sheet": sheet_input(),
                "columns": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "column": { "type": "string", "description": "The column's letter." },
                            "values": {
                                "type": "array",
                                "items": { "type": "string" },
                                "description": "Show the rows whose cell shows one of these texts, \"\" standing for empty cells.",
                            },
                            "conditions": {
                                "type": "array",
                                "items": {
                                    "type": "object",
                                    "properties": {
                                        "is": { "type": "string", "enum": ["equal", "not_equal", "greater", "greater_or_equal", "less", "less_or_equal", "begins_with", "ends_with", "contains", "not_contains"] },
                                        "value": { "type": "string", "description": "A number, a date such as \"2026-03-01\", or text, where ? stands for any character and * for any number of them." },
                                    },
                                    "required": ["is", "value"],
                                    "additionalProperties": false,
                                },
                                "maxItems": 2,
                                "description": "In place of `values`: one or two conditions on the cell.",
                            },
                            "any": { "type": "boolean", "description": "Whether meeting one of two conditions is enough. Defaults to false: both." },
                        },
                        "required": ["column"],
                        "additionalProperties": false,
                    },
                    "description": "What to filter by. A column given with neither values nor conditions has its condition taken off.",
                },
            })
        },
        required: &[],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(set_filter),
    },
    Tool {
        name: "define_name",
        title: "Define a name",
        description: "Gives a range, a number or a formula a name that formulas anywhere in the workbook can use (定义名称), changes what a name stands for, or deletes one. References in it always point to the same cells, wherever the name is used. get_workbook lists the names.",
        properties: || {
            json!({
                "name": { "type": "string", "description": "The name: letters, digits, _ and . without spaces, not starting with a digit and not like a cell's address." },
                "refers_to": { "type": "string", "description": "What it stands for, as a formula: \"销售!B2:B100\", \"0.13\" or \"SUM(A1:A9)\". \"\" deletes the name." },
                "sheet": { "type": "string", "description": "The sheet that references without a sheet's name are on. Omit for the one the user is looking at." },
            })
        },
        required: &["name", "refers_to"],
        hints: Hints::IDEMPOTENT,
        reach: Reach::OpenFile,
        run: Run::Edit(define_name),
    },
];

/// Excel sorts by at most 64 keys.
const MAX_KEYS: usize = 64;

fn sort_cells(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let (sheet, range) = range_of(args, open, "sheet", "range")?;
    let range = workable(open.content, sheet, range)?;
    let by_row = args.bool("by_row")?.unwrap_or(false);
    let header = args.bool("header")?.ok_or_else(|| {
        ToolError::new(
            "`header` is required: whether the first row of the range is headings, which stay on top.",
        )
    })?;
    let keys = args
        .objects("keys", &["by", "descending"])?
        .filter(|keys| !keys.is_empty())
        .ok_or_else(|| {
            ToolError::new("`keys` is required: what to sort by, such as [{\"by\": \"B\"}].")
        })?;
    if keys.len() > MAX_KEYS {
        return Err(ToolError::new(format!("Give at most {MAX_KEYS} keys.")));
    }
    let keys = keys
        .iter()
        .map(|key| {
            let written = key.required_str("by")?.trim();
            let line = if by_row {
                written
                    .parse::<u32>()
                    .ok()
                    .and_then(|row| row.checked_sub(1))
                    .filter(|row| (range.start.row..=range.end.row).contains(row))
            } else {
                parse_column(written)
                    .filter(|col| (range.start.col..=range.end.col).contains(col))
            };
            let line = line.ok_or_else(|| {
                ToolError::new(if by_row {
                    format!("{written:?} is not a row of {range}. Sorting by row, `by` is a row's number.")
                } else {
                    format!("{written:?} is not a column of {range}. `by` is a column's letter, such as \"{}\".", column_name(range.start.col))
                })
            })?;
            Ok(SortKey {
                line,
                descending: key.bool("descending")?.unwrap_or(false),
            })
        })
        .collect::<Result<Vec<_>, ToolError>>()?;
    let lines = if by_row { range.cols() } else { range.rows() } - u32::from(header);
    if lines < 2 {
        return Err(ToolError::new(format!(
            "{range} has {lines} {} to sort{}; it takes two or more.",
            if by_row { "columns" } else { "rows" },
            if header { " besides its headings" } else { "" }
        )));
    }
    if let Some(merge) = sheet.props().merges.iter().find(|m| m.intersects(&range)) {
        return Err(ToolError::new(format!(
            "The merged cells {merge} are in the range, and merged cells cannot be sorted. Take them apart with merge_cells first."
        )));
    }
    let options = SortOptions {
        keys,
        header,
        case_sensitive: args.bool("case_sensitive")?.unwrap_or(false),
        left_to_right: by_row,
    };
    let id = sheet.id();
    let answer = json!({ "sheet": sheet.name(), "sorted": range.to_string(), "lines": lines });
    plan_moving(
        open,
        move |tx| tx.sort(id, range, &options),
        Moved::Anywhere,
        |_| answer,
    )
}

const OPS: &[(&str, FilterOp)] = &[
    ("equal", FilterOp::Equal),
    ("not_equal", FilterOp::NotEqual),
    ("greater", FilterOp::Greater),
    ("greater_or_equal", FilterOp::GreaterOrEqual),
    ("less", FilterOp::Less),
    ("less_or_equal", FilterOp::LessOrEqual),
    ("begins_with", FilterOp::BeginsWith),
    ("ends_with", FilterOp::EndsWith),
    ("contains", FilterOp::Contains),
    ("not_contains", FilterOp::NotContains),
];

#[derive(Clone, Copy, PartialEq)]
enum Filtering {
    Set,
    Clear,
    Reapply,
    Remove,
}

/// What a column lets through, from one of `columns`; `None` takes its
/// condition off.
fn column_filter(entry: &Args) -> Result<Option<ColumnFilter>, ToolError> {
    let values = entry.str_list("values")?;
    let conditions = entry.objects("conditions", &["is", "value"])?;
    let any = entry.bool("any")?;
    match (values, conditions) {
        (Some(_), Some(_)) => Err(ToolError::new(
            "Give a column either `values` or `conditions`.",
        )),
        (None, None) => Ok(None),
        (Some(values), None) => Ok(Some(ColumnFilter::Values {
            blanks: values.iter().any(|value| value.trim().is_empty()),
            texts: values
                .into_iter()
                .filter(|value| !value.trim().is_empty())
                .map(str::to_owned)
                .collect::<BTreeSet<_>>(),
        })),
        (None, Some(conditions)) => {
            let mut conditions = conditions.iter().map(|condition| {
                let op = condition
                    .choice("is", OPS)?
                    .ok_or_else(|| ToolError::new("Each condition needs `is`."))?;
                let value = condition.required_str("value")?;
                // Each * tries every length, so many of them take forever.
                if value.chars().count() > 255 || value.matches('*').count() > 2 {
                    return Err(ToolError::new(
                        "A condition's `value` has at most 255 characters and two * in them.",
                    ));
                }
                Ok(Condition {
                    op,
                    value: value.to_owned(),
                })
            });
            let first = conditions
                .next()
                .ok_or_else(|| ToolError::new("`conditions` must have one or two of them."))??;
            let second = conditions.next().transpose()?;
            if conditions.next().is_some() {
                return Err(ToolError::new(
                    "A column takes at most two conditions. To pick several texts, list them in `values`.",
                ));
            }
            Ok(Some(ColumnFilter::Custom {
                first,
                second,
                and: !any.unwrap_or(false),
            }))
        }
    }
}

fn set_filter(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let workbook = open.content;
    let action = args
        .choice(
            "action",
            &[
                ("set", Filtering::Set),
                ("clear", Filtering::Clear),
                ("reapply", Filtering::Reapply),
                ("remove", Filtering::Remove),
            ],
        )?
        .unwrap_or(Filtering::Set);
    let has_range = args.str("range")?.is_some();
    let columns = args.objects("columns", &["column", "values", "conditions", "any"])?;
    if action != Filtering::Set && (has_range || columns.is_some()) {
        return Err(ToolError::new(
            "`range` and `columns` go with the action \"set\".",
        ));
    }
    let (sheet, range) = if has_range {
        let (sheet, range) = range_of(args, open, "sheet", "range")?;
        (sheet, Some(workable(open.content, sheet, range)?))
    } else {
        (sheet_of(args, open, "sheet")?, None)
    };
    let id = sheet.id();
    let now = sheet.props().filter.as_ref();
    let Some(filtered) = range.or(now.map(|filter| filter.range)) else {
        return Err(ToolError::new(format!(
            "{:?} has no filter. Give `range`, the table with its headings, to start one.",
            sheet.name()
        )));
    };
    match action {
        Filtering::Remove => {
            let answer = json!({ "sheet": sheet.name(), "filter": null });
            return plan(open, move |tx| tx.set_auto_filter(id, None), |_| answer);
        }
        Filtering::Clear => {
            return plan(
                open,
                move |tx| tx.clear_filter(id),
                |after| filter_info(after, id),
            );
        }
        Filtering::Reapply => {
            return plan(
                open,
                move |tx| tx.reapply_filter(id),
                |after| filter_info(after, id),
            );
        }
        Filtering::Set => {}
    }
    if range.is_none() && columns.as_ref().is_none_or(Vec::is_empty) {
        return Err(ToolError::new(
            "Nothing to change: give `range` to start a filter, or `columns` to filter by.",
        ));
    }
    if range.is_some_and(|range| range.rows() < 2) {
        return Err(ToolError::new(
            "A filter's range takes in the headings and the rows under them, such as \"A1:F200\".",
        ));
    }
    let mut changes: Vec<(u32, Option<ColumnFilter>)> = Vec::new();
    let mut missing = Vec::new();
    for entry in columns.unwrap_or_default() {
        let written = entry.required_str("column")?.trim();
        let col = parse_column(written)
            .filter(|col| (filtered.start.col..=filtered.end.col).contains(col))
            .ok_or_else(|| {
                ToolError::new(format!(
                    "{written:?} is not a column of the filter's range, {filtered}. Give a column's letter."
                ))
            })?;
        let filter = column_filter(&entry)?;
        if let Some(ColumnFilter::Values { texts, .. }) = &filter {
            // A text no cell shows is likely a slip, such as a number
            // without its format.
            let shown: BTreeSet<String> = sheet
                .cells()
                .filter(|(at, _)| at.col == col && at.row > filtered.start.row)
                .map(|(at, _)| workbook.display(id, at))
                .collect();
            for text in texts.difference(&shown).take(MAX_RESULTS) {
                missing.push(json!({ "column": column_name(col), "value": text }));
            }
        }
        changes.push((col, filter));
    }
    // A range given anew starts over; the same one keeps its conditions.
    let start = range.filter(|range| now.is_none_or(|filter| filter.range != *range));
    plan(
        open,
        move |tx| {
            if start.is_some() {
                tx.set_auto_filter(id, start)?;
            }
            changes
                .iter()
                .try_for_each(|(col, filter)| tx.filter_column(id, *col, filter.clone()))
        },
        |after| {
            let mut answer = filter_info(after, id);
            if !missing.is_empty() {
                answer["values_not_found"] = json!(missing);
            }
            answer
        },
    )
}

/// A sheet's filter after an edit.
fn filter_info(workbook: &Workbook, id: SheetId) -> Value {
    let Some((sheet, filter)) = workbook
        .sheet(id)
        .and_then(|sheet| Some((sheet, sheet.props().filter.as_ref()?)))
    else {
        return json!({ "filter": null });
    };
    let hidden = filter.hidden.len();
    let below = (filter.range.rows() - 1) as usize;
    json!({
        "sheet": sheet.name(),
        "filter": filter.range.to_string(),
        "filtered_columns": filter.columns.keys().map(|col| column_name(*col)).collect::<Vec<_>>(),
        "rows_shown": below.saturating_sub(hidden),
        "rows_hidden": hidden,
    })
}

fn define_name(args: &Args, open: &OpenWorkbook) -> Result<PreparedEdit, ToolError> {
    let workbook = open.content;
    let name = args.required_str("name")?.trim().to_owned();
    if !is_valid_name(&name) {
        return Err(ToolError::new(format!(
            "{name:?} cannot be a name: it starts with a letter, a Chinese character or _, has only letters, digits, _ and . after it, no spaces, and does not look like a cell's address."
        )));
    }
    let refers_to = args.required_str("refers_to")?.trim();
    let sheet = sheet_of(args, open, "sheet")?;
    let id = sheet.id();
    if refers_to.is_empty() {
        let Some(defined) = workbook.defined_name(&name) else {
            let names: Vec<&str> = workbook
                .names()
                .take(30)
                .map(|defined| defined.name.as_str())
                .collect();
            return Err(ToolError::new(format!(
                "There is no name {name:?} to delete. The workbook defines: {}.",
                if names.is_empty() {
                    "none".to_owned()
                } else {
                    names.join(", ")
                }
            )));
        };
        let answer = json!({ "deleted": defined.name });
        return plan(open, move |tx| tx.define_name(&name, None, id), |_| answer);
    }
    check_formula(format!("the name {name}"), refers_to)?;
    let mut formula = parse(refers_to)
        .map_err(|error| ToolError::new(format!("`refers_to` is not valid ({error}).")))?;
    let mut unknown = Vec::new();
    // Excel moves a name's relative references with the cell that uses it,
    // which nobody means.
    formula.map_refs(&mut |reference| {
        let mut reference = reference.clone();
        if let Some(sheet) = &reference.sheet
            && workbook.sheet_by_name(sheet).is_none()
        {
            unknown.push(sheet.clone());
        }
        match &mut reference.area {
            Area::Cell(at) => (at.row_abs, at.col_abs) = (true, true),
            Area::Range(a, b) => {
                (a.row_abs, a.col_abs) = (true, true);
                (b.row_abs, b.col_abs) = (true, true);
            }
            Area::Cols(a, b) | Area::Rows(a, b) => (a.abs, b.abs) = (true, true),
        }
        Some(reference)
    });
    if let Some(sheet) = unknown.first() {
        return Err(ToolError::new(format!(
            "`refers_to` names the sheet {sheet:?}, which the workbook does not have."
        )));
    }
    let text = formula.to_text();
    let key = name.clone();
    plan(
        open,
        move |tx| tx.define_name(&name, Some(&text), id),
        |after| {
            let defined = after.defined_name(&key);
            json!({
                "name": defined.map(|defined| defined.name.as_str()),
                "refers_to": defined.map(|defined| format!("={}", defined.refers_to)),
            })
        },
    )
}
