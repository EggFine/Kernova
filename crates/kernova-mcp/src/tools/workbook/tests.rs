use super::*;
use crate::tools::{Prepared, prepare, tools_for};
use kernova_format::WorkbookFormat;
use kernova_format::workbook::{export, import};
use kernova_sheet::{Color, HAlign, History, PageScale, Paper};
use std::collections::BTreeMap;

/// A workbook whose first sheet, 销售, holds `rows` as typed from A1, and
/// whose second, 汇总, is empty.
fn book(rows: &[&[&str]]) -> Workbook {
    let mut workbook = Workbook::new();
    let sheet = workbook.active();
    workbook
        .edit(Origin::User, |tx| {
            tx.rename_sheet(sheet, "销售")?;
            tx.add_sheet(Some("汇总"), None)?;
            for (row, cells) in rows.iter().enumerate() {
                for (col, text) in cells.iter().enumerate() {
                    tx.set_input(sheet, CellRef::new(row as u32, col as u32), text)?;
                }
            }
            Ok(())
        })
        .unwrap();
    workbook
}

fn sales() -> Workbook {
    book(&[
        &["产品", "单价", "数量", "金额"],
        &["笔", "2.5", "40", "=B2*C2"],
        &["本子", "12", "8", "=B3*C3"],
        &["橡皮", "1.2", "100", "=B4*C4"],
    ])
}

fn open(workbook: &Workbook) -> OpenWorkbook<'_> {
    let first = workbook.sheets()[0].id();
    Open::new(workbook, WorkbookSelection::cell(first, CellRef::new(0, 0)))
        .file_name(Some("销售.kns".into()))
}

fn read(workbook: &Workbook, tool: &str, args: Value) -> Value {
    match prepare(tool, &args, &open(workbook)) {
        Ok(Prepared::Read(answer)) => answer,
        Ok(_) => panic!("{tool} should only read"),
        Err(error) => panic!("{tool} was refused: {error}"),
    }
}

/// Prepares and applies an edit, returning its answer. Every edit must
/// undo to the exact workbook before it and redo to the one after.
fn edit(workbook: &mut Workbook, tool: &str, args: Value) -> Value {
    let prepared = match prepare(tool, &args, &open(workbook)) {
        Ok(Prepared::Edit(edit)) => edit,
        Ok(_) => panic!("{tool} should edit"),
        Err(error) => panic!("{tool} was refused: {error}"),
    };
    let before = workbook.clone();
    let (answer, transaction) = workbook
        .edit(Origin::Mcp, |tx| prepared.apply(tx))
        .unwrap_or_else(|error| panic!("{tool} was prepared but failed: {error}"));
    let after = workbook.clone();
    let mut history = History::default();
    history.record(transaction);
    history.undo(workbook).unwrap();
    assert_eq!(*workbook, before, "{tool} was not undone");
    history.redo(workbook).unwrap();
    assert_eq!(*workbook, after, "{tool} was not redone");
    answer
}

fn refusal(workbook: &Workbook, tool: &str, args: Value) -> String {
    match prepare(tool, &args, &open(workbook)) {
        Err(error) => error.message().to_owned(),
        Ok(_) => panic!("{tool} should have been refused: {args}"),
    }
}

/// What a cell of the first sheet shows.
fn shows(workbook: &Workbook, at: &str) -> String {
    workbook.display(workbook.sheets()[0].id(), at.parse().unwrap())
}

/// What a cell of a sheet was set to.
fn typed(workbook: &Workbook, sheet: &str, at: &str) -> String {
    workbook
        .sheet_by_name(sheet)
        .unwrap()
        .cell(at.parse().unwrap())
        .map(read::typed_text)
        .unwrap_or_default()
}

fn style<'a>(workbook: &'a Workbook, at: &str) -> &'a kernova_sheet::CellStyle {
    workbook.cell_style(workbook.sheets()[0].id(), at.parse().unwrap())
}

#[test]
fn get_workbook_describes_the_sheets_and_names() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "define_name",
        json!({ "name": "金额", "refers_to": "D2:D4" }),
    );
    edit(
        &mut workbook,
        "set_sheet_view",
        json!({ "frozen_rows": 1, "gridlines": false }),
    );
    edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "hide", "sheet": "汇总" }),
    );
    let answer = read(&workbook, "get_workbook", json!({}));
    assert_eq!(answer["file"], "销售.kns");
    assert_eq!(answer["mode"], "window");
    assert_eq!(answer["shown_sheet"], "销售");
    assert_eq!(
        answer["sheets"],
        json!([
            {
                "id": "ws1",
                "name": "销售",
                "position": 1,
                "used_range": "A1:D4",
                "formulas": 3,
                "frozen_rows": 1,
                "frozen_columns": 0,
                "gridlines": false,
            },
            { "id": "ws2", "name": "汇总", "position": 2, "hidden": true, "used_range": null },
        ])
    );
    assert_eq!(
        answer["names"],
        json!([{ "name": "金额", "refers_to": "=销售!$D$2:$D$4" }])
    );
    assert!(refusal(&workbook, "get_workbook", json!({ "x": 1 })).contains("no arguments"));
}

#[test]
fn read_cells_gives_rows_as_the_user_sees_them_and_formulas_apart() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "format_cells",
        json!({ "range": "B2:B4", "number_format": "¥#,##0.00" }),
    );
    let answer = read(&workbook, "read_cells", json!({}));
    assert_eq!(answer["sheet"], "销售");
    assert_eq!(answer["range"], "A1:D4");
    assert_eq!(answer["columns"], json!(["A", "B", "C", "D"]));
    assert_eq!(
        answer["rows"][1],
        json!({ "row": 2, "cells": ["笔", "¥2.50", "40", "100"] })
    );
    // One formula filled down is given once.
    assert_eq!(
        answer["formulas"],
        json!([{ "cells": "D2:D4", "formula": "=B2*C2" }])
    );
    assert!(answer.get("next").is_none());

    let stored = read(
        &workbook,
        "read_cells",
        json!({ "range": "A2:E2", "stored": true }),
    );
    assert_eq!(
        stored["rows"],
        json!([{ "row": 2, "cells": ["笔", 2.5, 40.0, 100.0] }])
    );

    let empty = read(&workbook, "read_cells", json!({ "sheet": "汇总" }));
    assert_eq!(empty["rows"], json!([]));
    assert_eq!(empty["used_range"], Value::Null);
}

#[test]
fn what_a_formula_spills_is_read_like_any_cell() {
    let workbook = book(&[&["3", "=SORT(A1:A3)*2"], &["1"], &["2"]]);
    let answer = read(&workbook, "read_cells", json!({}));
    assert_eq!(answer["used_range"], json!("A1:B3"));
    assert_eq!(
        answer["rows"],
        json!([
            { "row": 1, "cells": ["3", "2"] },
            { "row": 2, "cells": ["1", "4"] },
            { "row": 3, "cells": ["2", "6"] },
        ])
    );
    assert_eq!(answer["filled_by_one_formula"], json!(["B1:B3"]));
    assert_eq!(
        answer["formulas"],
        json!([{ "cells": "B1", "formula": "=SORT(A1:A3)*2" }])
    );
    let found = read(&workbook, "find_cells", json!({ "query": "6" }));
    assert_eq!(
        found["matches"],
        json!([{ "sheet": "销售", "cell": "B3", "shows": "6" }])
    );
    let columns = read(&workbook, "read_cells", json!({ "range": "B:B" }));
    assert_eq!(columns["range"], json!("B1:B3"));
}

#[test]
fn read_cells_takes_columns_rows_other_sheets_and_names() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "define_name",
        json!({ "name": "单价", "refers_to": "=B2:B4" }),
    );
    let columns = read(&workbook, "read_cells", json!({ "range": "B:C" }));
    assert_eq!(columns["range"], "B1:C4");
    let row = read(&workbook, "read_cells", json!({ "range": "1:1" }));
    assert_eq!(row["range"], "A1:D1");
    let other = read(&workbook, "read_cells", json!({ "range": "'汇总'!A1:B2" }));
    assert_eq!(other["sheet"], "汇总");
    let by_id = read(&workbook, "read_cells", json!({ "sheet": "ws2" }));
    assert_eq!(by_id["sheet"], "汇总");
    let named = read(&workbook, "read_cells", json!({ "range": "单价" }));
    assert_eq!(named["range"], "B2:B4");

    for odd in [
        "A", "1", "ZZZZ99", "A0", "A1048577", "XFE1", "", "A1:", "B2 D10",
    ] {
        let message = refusal(&workbook, "read_cells", json!({ "range": odd }));
        assert!(message.contains("is not cells"), "{odd}: {message}");
    }
    assert!(
        refusal(&workbook, "read_cells", json!({ "sheet": "库存" })).contains("\"销售\", \"汇总\"")
    );
    assert!(
        refusal(
            &workbook,
            "read_cells",
            json!({ "sheet": "销售", "range": "汇总!A1" })
        )
        .contains("Give one of them")
    );
}

#[test]
fn long_ranges_are_read_in_parts() {
    let mut workbook = Workbook::new();
    let sheet = workbook.active();
    workbook
        .edit(Origin::User, |tx| {
            for row in 0..1200 {
                for col in 0..10 {
                    let value = CellValue::Number(f64::from(row * 10 + col));
                    tx.set_value(sheet, CellRef::new(row, col), value)?;
                }
            }
            tx.set_input(sheet, CellRef::new(0, 300), "远")
        })
        .unwrap();
    let mut range = Some("A1:J1200".to_owned());
    let mut rows = 0;
    while let Some(next) = range.take() {
        let answer = read(&workbook, "read_cells", json!({ "range": next }));
        rows += answer["rows"].as_array().unwrap().len();
        range = answer["next"].as_str().map(str::to_owned);
    }
    assert_eq!(rows, 1200);
    let wide = read(&workbook, "read_cells", json!({ "range": "1:1" }));
    assert_eq!(wide["range"], "A1:GR1");
    assert_eq!(wide["more_columns"], "GS1:KO1");
    // A whole sheet is only what it uses.
    let whole = read(&workbook, "read_cells", json!({ "range": "A1:XFD1048576" }));
    assert!(whole["rows"].as_array().unwrap().len() >= 25);
}

#[test]
fn long_text_is_cut_unless_its_cell_is_read_alone() {
    let mut workbook = Workbook::new();
    let sheet = workbook.active();
    let long = "长".repeat(5000);
    workbook
        .edit(Origin::User, |tx| {
            tx.set_input(sheet, CellRef::new(0, 0), &long)
        })
        .unwrap();
    let cut = read(&workbook, "read_cells", json!({ "range": "A1:B2" }));
    assert_eq!(cut["cut_cells"], json!(["A1"]));
    assert!(cut["rows"][0]["cells"][0].as_str().unwrap().chars().count() < 1100);
    let whole = read(&workbook, "read_cells", json!({ "range": "A1" }));
    assert_eq!(whole["rows"][0]["cells"][0], long);
}

#[test]
fn read_cells_tells_of_merges_hidden_lines_and_formats() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "format_cells",
        json!({ "range": "A1:D1", "bold": true, "fill": "#D9E1F2", "borders": ["bottom"], "border_style": "medium" }),
    );
    edit(
        &mut workbook,
        "merge_cells",
        json!({ "range": "A6:D6", "center": true }),
    );
    edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "hide", "rows": "3:4" }),
    );
    edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "hide", "columns": "C" }),
    );
    let answer = read(&workbook, "read_cells", json!({ "formats": true }));
    assert_eq!(answer["merged"], json!(["A6:D6"]));
    assert_eq!(answer["hidden_rows"], json!(["3:4"]));
    assert_eq!(answer["hidden_columns"], json!(["C"]));
    assert_eq!(
        answer["formats"],
        json!([
            {
                "cells": "A1:D1",
                "bold": true,
                "fill": "#D9E1F2",
                "cell_borders": { "bottom": { "style": "medium" } },
            },
            { "cells": "A6", "horizontal_align": "center" },
        ])
    );
}

#[test]
fn find_cells_searches_what_shows_or_what_was_typed() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "汇总!A1", "rows": [["笔记本", "=销售!D2"]] }),
    );
    let answer = read(&workbook, "find_cells", json!({ "query": "笔" }));
    assert_eq!(answer["total"], 2);
    assert_eq!(
        answer["matches"],
        json!([
            { "sheet": "销售", "cell": "A2", "shows": "笔" },
            { "sheet": "汇总", "cell": "A1", "shows": "笔记本" },
        ])
    );
    let whole = read(
        &workbook,
        "find_cells",
        json!({ "query": "笔", "whole_cell": true }),
    );
    assert_eq!(whole["total"], 1);
    let formulas = read(
        &workbook,
        "find_cells",
        json!({ "query": "b2*", "look_in": "formulas", "sheet": "销售" }),
    );
    assert_eq!(
        formulas["matches"],
        json!([{ "sheet": "销售", "cell": "D2", "typed": "=B2*C2", "shows": "100" }])
    );
    let within = read(
        &workbook,
        "find_cells",
        json!({ "query": "100", "range": "D:D" }),
    );
    assert_eq!(within["matches"][0]["formula"], "=B2*C2");
    assert_eq!(within["total"], 1);
    assert!(refusal(&workbook, "find_cells", json!({ "query": "" })).contains("empty"));
    assert!(
        refusal(
            &workbook,
            "find_cells",
            json!({ "query": "x", "look_in": "notes" })
        )
        .contains("\"shown\" or \"formulas\"")
    );
}

#[test]
fn get_selected_cells_gives_the_selection_and_the_table_around_it() {
    let workbook = sales();
    let sheet = workbook.sheets()[0].id();
    let selection = WorkbookSelection::new(
        sheet,
        vec!["A2:B3".parse().unwrap(), "D:D".parse().unwrap()],
        "D1".parse().unwrap(),
    );
    let given = Open::new(&workbook, selection);
    let Ok(Prepared::Read(answer)) = prepare("get_selected_cells", &json!({}), &given) else {
        panic!("it should read");
    };
    assert_eq!(answer["sheet"], "销售");
    assert_eq!(answer["selected"], json!(["A2:B3", "D:D"]));
    assert_eq!(
        answer["active_cell"],
        json!({ "cell": "D1", "shows": "金额" })
    );
    assert_eq!(answer["data_around"], "A1:D4");
    assert_eq!(answer["contents"][0]["range"], "D1:D4");
    assert_eq!(answer["contents"][1]["range"], "A2:B3");

    // A selection the workbook no longer has is not a reason to fail.
    let stale = WorkbookSelection::new(SheetId(99), Vec::new(), CellRef::new(u32::MAX, 7));
    let given = Open::new(&workbook, stale);
    let Ok(Prepared::Read(answer)) = prepare("get_selected_cells", &json!({}), &given) else {
        panic!("it should read");
    };
    assert_eq!(answer["selected"], json!(["A1"]));
}

#[test]
fn set_cells_types_a_block_and_tells_what_formulas_show() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "set_cells",
        json!({
            "cell": "A5",
            "rows": [
                ["尺子", 3, 20, "=B5*C5"],
                ["合计", null, "=SUM(C2:C5)", "=SUM(D2:D5)"],
                ["15%", "2026-03-01", "'007", true],
            ],
        }),
    );
    assert_eq!(answer["range"], "A5:D7");
    assert_eq!(answer["set"], 11);
    assert_eq!(answer["replaced"], 0);
    assert_eq!(
        answer["results"],
        json!({ "D5": "60", "C6": "168", "D6": "376" })
    );
    assert!(answer.get("new_errors").is_none());
    assert_eq!(shows(&workbook, "D6"), "376");
    assert_eq!(shows(&workbook, "A7"), "15%");
    assert_eq!(shows(&workbook, "B7"), "2026-03-01");
    let sheet = workbook.sheets()[0].id();
    assert_eq!(
        workbook.value(sheet, "C7".parse().unwrap()),
        CellValue::Text("007".into())
    );
    assert_eq!(
        workbook.value(sheet, "D7".parse().unwrap()),
        CellValue::Bool(true)
    );

    // Null leaves a cell alone and "" clears it.
    let answer = edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "B5", "rows": [[null, ""]] }),
    );
    assert_eq!(answer["replaced"], 1);
    assert_eq!(shows(&workbook, "B5"), "3");
    assert_eq!(shows(&workbook, "C5"), "");
}

#[test]
fn set_cells_beside_a_table_takes_on_its_look() {
    let mut workbook = book(&[
        &["区域", "一月", "二月", "三月"],
        &["华东", "12800", "13950", "15210"],
        &["华南", "9400", "10120", "9980"],
        &["华北", "7600", "8050", "8420"],
    ]);
    for look in [
        json!({ "range": "A1:D1", "bold": true, "fill": "#DDE8F7", "horizontal_align": "center" }),
        json!({ "range": "B2:D4", "number_format": "#,##0" }),
    ] {
        edit(&mut workbook, "format_cells", look);
    }
    let before = workbook.clone();
    let answer = edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "E1", "rows": [["合计"], ["=SUM(B2:D2)"], ["=SUM(B3:D3)"], ["=SUM(B4:D4)"]] }),
    );
    assert_eq!(answer["formatted_as_beside"], 4);
    assert_eq!(answer["results"]["E2"], "41,960");
    let totals = edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "A5", "rows": [["合计", "=SUM(B2:B4)", 1200, "1,500", "15%"]] }),
    );
    assert_eq!(style(&workbook, "E1"), style(&before, "D1"));
    for cell in ["E4", "B5", "C5", "D5"] {
        assert_eq!(style(&workbook, cell), style(&before, "D4"), "{cell}");
    }
    // What was typed with a format keeps that, and the name of the row is as
    // plain as the others.
    assert_eq!(shows(&workbook, "E5"), "15%");
    assert!(style(&workbook, "A5").is_default());
    assert_eq!(totals["formatted_as_beside"], 2);
    // A cell apart from the table is on its own.
    let apart = edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "G2", "rows": [[5]] }),
    );
    assert_eq!(apart.get("formatted_as_beside"), None);
}

#[test]
fn set_cells_tells_of_errors_anywhere_and_unknown_functions() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "B2", "rows": [["两块五"]] }),
    );
    assert_eq!(
        answer["new_errors"],
        json!({ "total": 1, "cells": [{ "cell": "销售!D2", "shows": "#VALUE!" }] })
    );
    // An error that was there already is not new.
    let answer = edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "F1", "rows": [["=STOCKHISTORY(1,A1:A2,B1:B2)"]] }),
    );
    assert_eq!(answer["unknown_functions"], json!(["STOCKHISTORY"]));
    assert!(
        answer["known_functions"]
            .as_str()
            .unwrap()
            .contains("VLOOKUP")
    );
    assert_eq!(answer["results"], json!({ "F1": "#NAME?" }));
    assert_eq!(answer["new_errors"]["total"], 1);
}

#[test]
fn set_cells_refuses_what_it_cannot_set() {
    let mut workbook = sales();
    let message = refusal(
        &workbook,
        "set_cells",
        json!({ "cell": "A5", "rows": [["好", "=SUM(A1"]] }),
    );
    assert!(
        message.contains("B5") && message.contains("=SUM(A1"),
        "{message}"
    );
    let message = refusal(
        &workbook,
        "set_cells",
        json!({ "cell": "A5", "rows": [["=SUM(表1[数量])"]] }),
    );
    assert!(message.contains("table references"), "{message}");
    let deep = format!("={}1{}", "ABS(".repeat(400), ")".repeat(400));
    let args = json!({ "cell": "A5", "rows": [[deep]] });
    assert!(refusal(&workbook, "set_cells", args).contains("not valid"));
    for (rows, why) in [
        (json!("x"), "array of rows"),
        (json!(["x"]), "Row 1"),
        (json!([[{ "a": 1 }]]), "must be text"),
        (json!([[null]]), "sets no cell"),
        (json!([]), "sets no cell"),
        (json!([["x".repeat(40_000)]]), "too long"),
    ] {
        let message = refusal(
            &workbook,
            "set_cells",
            json!({ "cell": "A5", "rows": rows }),
        );
        assert!(message.contains(why), "{message}");
    }
    assert!(
        refusal(
            &workbook,
            "set_cells",
            json!({ "cell": "XFD1", "rows": [["a", "b"]] })
        )
        .contains("sheet's edge")
    );
    assert!(
        refusal(
            &workbook,
            "set_cells",
            json!({ "cell": "A1:B2", "rows": [["a"]] })
        )
        .contains("one cell")
    );
    assert!(
        refusal(&workbook, "set_cells", json!({ "cell": "A1" })).contains("`rows` is required")
    );
    edit(&mut workbook, "merge_cells", json!({ "range": "A8:C8" }));
    let message = refusal(
        &workbook,
        "set_cells",
        json!({ "cell": "A8", "rows": [["标题", "丢了"]] }),
    );
    assert!(message.contains("A8:C8"), "{message}");
}

#[test]
fn an_edit_that_changes_nothing_says_so() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "A2", "rows": [["笔"]] }),
    );
    assert_eq!(answer["changed"], false);
}

#[test]
fn replace_in_cells_types_the_result_in_again() {
    let mut workbook = book(&[
        &["100元", "'007元", "=A9&\"元\"", "0.123456789012元"],
        &["元", "Abc", "1234.5", "abc"],
    ]);
    let answer = edit(
        &mut workbook,
        "replace_in_cells",
        json!({ "find": "元", "replace": "" }),
    );
    assert_eq!(answer["replaced"], 5);
    assert_eq!(answer["changed_cells"], 5);
    let sheet = workbook.sheets()[0].id();
    let value = |at: &str| workbook.value(sheet, at.parse().unwrap());
    assert_eq!(value("A1"), CellValue::Number(100.0));
    assert_eq!(value("D1"), CellValue::Number(0.123456789012));
    assert_eq!(value("A2"), CellValue::Empty);
    assert_eq!(typed(&workbook, "销售", "C1"), "=A9&\"\"");

    let mut workbook = book(&[&["Abc", "abc", "'0017"]]);
    edit(
        &mut workbook,
        "replace_in_cells",
        json!({ "find": "abc", "replace": "x", "case_sensitive": false }),
    );
    assert_eq!(shows(&workbook, "A1"), "x");
    // Text made of digits on purpose stays text.
    edit(
        &mut workbook,
        "replace_in_cells",
        json!({ "find": "1", "replace": "2" }),
    );
    assert_eq!(shows(&workbook, "C1"), "0027");

    let message = refusal(
        &sales(),
        "replace_in_cells",
        json!({ "find": "C2", "replace": ")" }),
    );
    assert!(message.contains("销售!D2"), "{message}");
    assert!(
        refusal(
            &sales(),
            "replace_in_cells",
            json!({ "find": "没有", "replace": "x" })
        )
        .contains("in no cell")
    );
    assert!(
        refusal(
            &sales(),
            "replace_in_cells",
            json!({ "find": "笔", "replace": "x", "all_sheets": true, "sheet": "销售" })
        )
        .contains("either")
    );
}

#[test]
fn clear_cells_clears_contents_formats_or_both() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "format_cells",
        json!({ "range": "A1:D1", "bold": true }),
    );
    let answer = edit(
        &mut workbook,
        "clear_cells",
        json!({ "range": "A1:B1, 4:4" }),
    );
    assert_eq!(answer["cells"], 6);
    assert_eq!(answer["cleared"], json!(["A1:B1", "A4:D4"]));
    assert_eq!(shows(&workbook, "A1"), "");
    assert!(style(&workbook, "A1").bold);
    edit(
        &mut workbook,
        "clear_cells",
        json!({ "range": "C:C", "what": "formats" }),
    );
    assert_eq!(shows(&workbook, "C1"), "数量");
    assert!(!style(&workbook, "C1").bold);
    edit(
        &mut workbook,
        "clear_cells",
        json!({ "range": "D1", "what": "all" }),
    );
    assert!(workbook.sheets()[0].cell("D1".parse().unwrap()).is_none());
    let nothing = edit(&mut workbook, "clear_cells", json!({ "range": "汇总!A:C" }));
    assert_eq!(nothing["changed"], false);
}

#[test]
fn fill_cells_fills_formulas_and_series() {
    let mut workbook = book(&[
        &["1", "5", "2026-01-30", "周一", "第1周", "3"],
        &["3", "=A2*2"],
    ]);
    let answer = edit(
        &mut workbook,
        "fill_cells",
        json!({ "from": "B2", "to": "B3:B5" }),
    );
    assert_eq!(answer["filled"], "B3:B5");
    assert_eq!(typed(&workbook, "销售", "B5"), "=A5*2");
    edit(
        &mut workbook,
        "fill_cells",
        json!({ "from": "A1:A2", "to": "A1:A5" }),
    );
    assert_eq!(shows(&workbook, "A5"), "9");
    edit(
        &mut workbook,
        "fill_cells",
        json!({ "from": "C1", "to": "C1:C4", "series": "months" }),
    );
    assert_eq!(shows(&workbook, "C2"), "2026-02-28");
    edit(
        &mut workbook,
        "fill_cells",
        json!({ "from": "E1", "to": "E3" }),
    );
    assert_eq!(shows(&workbook, "E3"), "第3周");
}

#[test]
fn fill_cells_steps_stops_and_copies_either_way() {
    let mut workbook = book(&[&["", "", "", "", "a"], &["", "", "", "", "b"], &["2"]]);
    edit(
        &mut workbook,
        "fill_cells",
        json!({ "from": "A3", "to": "A3:F3", "series": "growth", "step": 2, "stop": 20 }),
    );
    let row: Vec<String> = ["A3", "B3", "C3", "D3", "E3"]
        .map(|at| shows(&workbook, at))
        .to_vec();
    assert_eq!(row, ["2", "4", "8", "16", ""]);
    // Copies going up line up with the cells they start from.
    let mut workbook = book(&[&[""], &[""], &[""], &["甲"], &["乙"]]);
    edit(
        &mut workbook,
        "fill_cells",
        json!({ "from": "A4:A5", "to": "A1:A5", "series": "copy" }),
    );
    let column: Vec<String> = ["A1", "A2", "A3", "A4", "A5"]
        .map(|at| shows(&workbook, at))
        .to_vec();
    assert_eq!(column, ["乙", "甲", "乙", "甲", "乙"]);

    let refused = |args: Value| refusal(&workbook, "fill_cells", args);
    assert!(refused(json!({ "from": "A4", "to": "B5" })).contains("does not carry on"));
    assert!(refused(json!({ "from": "A4", "to": "A4" })).contains("does not carry on"));
    assert!(refused(json!({ "from": "A4", "to": "A9:A12" })).contains("does not carry on"));
    assert!(refused(json!({ "from": "C1", "to": "C1:C5" })).contains("is empty"));
    assert!(
        refused(json!({ "from": "A4", "to": "A4:A9", "series": "linear" })).contains("no number")
    );
    assert!(refused(json!({ "from": "A4", "to": "A4:A9", "step": 2 })).contains("`step`"));
    assert!(refused(json!({ "from": "A4", "to": "A4:A1048576" })).contains("at most"));
    let dates = book(&[&["2026-01-01"]]);
    let refused = |args: Value| refusal(&dates, "fill_cells", args);
    assert!(
        refused(json!({ "from": "A1", "to": "A1:A9", "series": "days", "step": 1e300 }))
            .contains("whole number")
    );
    assert!(
        refused(json!({ "from": "A1", "to": "A1:A150000", "series": "weekdays" }))
            .contains("too long")
    );
}

#[test]
fn copy_cells_copies_all_or_a_part_of_what_cells_have() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "format_cells",
        json!({ "range": "D2", "bold": true }),
    );
    let answer = edit(
        &mut workbook,
        "copy_cells",
        json!({ "from": "D2:D4", "to": "F2" }),
    );
    assert_eq!(answer["to"], "销售!F2:F4");
    assert_eq!(typed(&workbook, "销售", "F2"), "=D2*E2");
    assert!(style(&workbook, "F2").bold);
    let answer = edit(
        &mut workbook,
        "copy_cells",
        json!({ "from": "A1:D4", "to": "A1", "to_sheet": "汇总", "what": "values", "transpose": true }),
    );
    assert_eq!(answer["to"], "汇总!A1:D4");
    assert_eq!(typed(&workbook, "汇总", "B4"), "100");
    edit(
        &mut workbook,
        "copy_cells",
        json!({ "from": "D2", "to": "B2:B4", "what": "formats" }),
    );
    assert!(style(&workbook, "B4").bold);
    assert_eq!(shows(&workbook, "B4"), "1.2");
    edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "resize", "columns": "A", "size": 30 }),
    );
    edit(
        &mut workbook,
        "copy_cells",
        json!({ "from": "A:A", "to": "汇总!C:D", "what": "column_widths" }),
    );
    assert_eq!(workbook.sheets()[1].column_width(3), 30.0);
    // A whole column goes to a whole column.
    let answer = edit(
        &mut workbook,
        "copy_cells",
        json!({ "from": "A:A", "to": "H:H" }),
    );
    assert_eq!(answer["to"], "销售!H1:H4");
    assert!(
        refusal(
            &workbook,
            "copy_cells",
            json!({ "from": "A1:D4", "to": "XFC1" })
        )
        .contains("sheet's edge")
    );
    assert!(
        refusal(
            &workbook,
            "copy_cells",
            json!({ "from": "A1:D4", "to": "A1", "to_sheet": "没有" })
        )
        .contains("no sheet")
    );
}

#[test]
fn move_cells_takes_references_along() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "move_cells",
        json!({ "from": "B1:B4", "to": "汇总!A1" }),
    );
    assert_eq!(answer["replaced"], 0);
    assert_eq!(typed(&workbook, "销售", "D2"), "=汇总!A2*C2");
    assert_eq!(shows(&workbook, "D2"), "100");
    assert_eq!(shows(&workbook, "B2"), "");
    let answer = edit(
        &mut workbook,
        "move_cells",
        json!({ "from": "D2:D4", "to": "C2" }),
    );
    assert_eq!(answer["replaced"], 3);
    // The formulas now refer to cells that were written over.
    assert_eq!(answer["new_errors"]["total"], 3);
    assert!(
        refusal(&workbook, "move_cells", json!({ "from": "A1", "to": "A1" })).contains("already")
    );
    edit(&mut workbook, "merge_cells", json!({ "range": "A8:B9" }));
    assert!(
        refusal(
            &workbook,
            "move_cells",
            json!({ "from": "A8:B8", "to": "F1" })
        )
        .contains("A8:B9")
    );
}

#[test]
fn format_cells_sets_and_resets_every_property() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "format_cells",
        json!({
            "range": "B2:C4", "bold": true, "italic": true, "underline": true,
            "strikethrough": true, "font": "等线", "font_size": 12.5, "color": "#C00000",
            "fill": "#FFF2CC", "number_format": "0.00", "horizontal_align": "center",
            "vertical_align": "top", "wrap": true, "borders": ["all"], "border_style": "double",
            "border_color": "#0000FF",
        }),
    );
    assert_eq!(answer["formatted"], json!(["B2:C4"]));
    assert_eq!(answer["example"], json!({ "cell": "B2", "shows": "2.50" }));
    let read_back = read(
        &workbook,
        "read_cells",
        json!({ "range": "B2:C4", "formats": true }),
    );
    let line = json!({ "style": "double", "color": "#0000FF" });
    assert_eq!(
        read_back["formats"],
        json!([{
            "cells": "B2:C4", "bold": true, "italic": true, "underline": true,
            "strikethrough": true, "font": "等线", "font_size": 12.5, "color": "#C00000",
            "fill": "#FFF2CC", "number_format": "0.00", "horizontal_align": "center",
            "vertical_align": "top", "wrap": true, "cell_borders": { "all_sides": line },
        }])
    );
    edit(
        &mut workbook,
        "format_cells",
        json!({
            "range": "B2:C4", "bold": false, "italic": false, "underline": false,
            "strikethrough": false, "font": "", "font_size": 0, "color": "", "fill": "",
            "number_format": "General", "horizontal_align": "general",
            "vertical_align": "bottom", "wrap": false, "borders": ["all"], "border_style": "none",
        }),
    );
    assert!(style(&workbook, "B2").is_default());
}

#[test]
fn format_cells_draws_borders_around_and_inside_a_range() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "format_cells",
        json!({ "range": "A1:C3", "borders": ["outside"], "border_style": "medium" }),
    );
    let corner = style(&workbook, "A1").borders;
    assert!(corner.top.is_some() && corner.left.is_some());
    assert!(corner.right.is_none() && corner.bottom.is_none());
    assert!(style(&workbook, "B2").borders.is_none());
    assert!(style(&workbook, "B3").borders.bottom.is_some());
    edit(
        &mut workbook,
        "format_cells",
        json!({ "range": "A1:C3", "borders": ["inside"] }),
    );
    let middle = style(&workbook, "B2").borders;
    assert_eq!(middle, kernova_sheet::Borders::all_thin());
    let corner = style(&workbook, "A1").borders;
    assert_eq!(corner.top.unwrap().kind, kernova_sheet::BorderKind::Medium);
    assert_eq!(corner.right.unwrap().kind, kernova_sheet::BorderKind::Thin);
    // A single cell has only an outside.
    edit(
        &mut workbook,
        "format_cells",
        json!({ "range": "D4", "borders": ["all"] }),
    );
    assert_eq!(
        style(&workbook, "D4").borders,
        kernova_sheet::Borders::all_thin()
    );
}

#[test]
fn format_cells_formats_the_used_part_of_whole_columns() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "format_cells",
        json!({ "range": "B:B, 1:1", "bold": true }),
    );
    assert_eq!(answer["formatted"], json!(["B1:B4", "A1:D1"]));
    let refused = |args: Value| refusal(&workbook, "format_cells", args);
    assert!(refused(json!({ "range": "汇总!A:A", "bold": true })).contains("is empty"));
    assert!(refused(json!({ "range": "A1:Z100000", "bold": true })).contains("at most"));
    assert!(refused(json!({ "range": "A1" })).contains("Nothing to change"));
    assert!(refused(json!({ "range": "A1", "color": "red" })).contains("#RRGGBB"));
    assert!(refused(json!({ "range": "A1", "font_size": 500 })).contains("409"));
    assert!(refused(json!({ "range": "A1", "borders": ["diagonal"] })).contains("diagonal"));
    assert!(refused(json!({ "range": "A1", "borders": [] })).contains("at least one"));
    assert!(refused(json!({ "range": "A1", "border_style": "thin" })).contains("`borders`"));
    assert!(refused(json!({ "range": "A1", "bold": "yes" })).contains("true or false"));
    assert!(refused(json!({ "range": "A1, 汇总!A1", "bold": true })).contains("different sheets"));
}

#[test]
fn merge_cells_keeps_content_unless_told_to_drop_it() {
    let mut workbook = sales();
    let message = refusal(&workbook, "merge_cells", json!({ "range": "A1:D1" }));
    assert!(
        message.contains("3 cells") && message.contains("B1"),
        "{message}"
    );
    let answer = edit(
        &mut workbook,
        "merge_cells",
        json!({ "range": "A1:D1", "discard": true, "center": true }),
    );
    assert_eq!(answer["emptied_cells"], 3);
    assert_eq!(style(&workbook, "A1").h_align, HAlign::Center);
    assert_eq!(shows(&workbook, "B1"), "");
    let answer = edit(
        &mut workbook,
        "merge_cells",
        json!({ "range": "F1:G3", "action": "merge_each_row" }),
    );
    assert_eq!(answer["merged"], json!(["F1:G1", "F2:G2", "F3:G3"]));
    let answer = edit(
        &mut workbook,
        "merge_cells",
        json!({ "range": "A1:F2", "action": "unmerge" }),
    );
    assert_eq!(answer["unmerged_total"], 3);
    assert_eq!(workbook.sheets()[0].props().merges.len(), 1);
    assert!(refusal(&workbook, "merge_cells", json!({ "range": "A9" })).contains("two cells"));
    assert!(
        refusal(&workbook, "merge_cells", json!({ "range": "A9:B9, B9:C9" })).contains("overlap")
    );
    assert!(
        refusal(
            &workbook,
            "merge_cells",
            json!({ "range": "A9:B9", "action": "unmerge" })
        )
        .contains("no merged cells")
    );
}

#[test]
fn rows_and_columns_go_in_and_out_with_formulas_following() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "insert", "rows": "2:3" }),
    );
    assert_eq!(answer["count"], 2);
    assert_eq!(answer["used_range"], "A1:D6");
    assert_eq!(typed(&workbook, "销售", "D4"), "=B4*C4");
    let answer = edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "delete", "columns": "C" }),
    );
    assert_eq!(answer["deleted_filled_cells"], 4);
    assert_eq!(
        answer["new_errors"]["cells"][0],
        json!({ "cell": "销售!C4", "shows": "#REF!" })
    );
    // Errors that only moved are not new.
    let answer = edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "delete", "rows": "2" }),
    );
    assert!(answer.get("new_errors").is_none(), "{answer}");
    let answer = edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "insert", "columns": "A:B" }),
    );
    assert!(answer.get("new_errors").is_none(), "{answer}");
}

#[test]
fn rows_and_columns_are_sized_hidden_and_shown() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "resize", "rows": 1, "size": 30 }),
    );
    assert_eq!(workbook.sheets()[0].row_height(0), 30.0);
    edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "resize", "rows": "1" }),
    );
    assert_eq!(workbook.sheets()[0].row_height(0), 15.0);
    edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "hide", "columns": "汇总!B:C" }),
    );
    assert_eq!(workbook.sheets()[1].column_width(2), 0.0);
    let answer = edit(
        &mut workbook,
        "edit_rows_columns",
        json!({ "action": "show", "sheet": "汇总", "columns": "A:XFD" }),
    );
    assert_eq!(answer["count"], 2);

    let refused = |args: Value| refusal(&workbook, "edit_rows_columns", args);
    assert!(refused(json!({ "action": "insert" })).contains("either `rows`"));
    assert!(refused(json!({ "action": "insert", "rows": "1", "columns": "A" })).contains("either"));
    assert!(refused(json!({ "action": "insert", "rows": "A:C" })).contains("not rows"));
    assert!(refused(json!({ "action": "insert", "columns": "3" })).contains("not columns"));
    assert!(refused(json!({ "action": "delete", "rows": "0" })).contains("not rows"));
    assert!(refused(json!({ "action": "delete", "rows": 2.5 })).contains("not rows"));
    assert!(refused(json!({ "action": "insert", "rows": "1:1048576" })).contains("sheet's edge"));
    assert!(refused(json!({ "action": "resize", "rows": "1", "size": 0 })).contains("more than 0"));
    assert!(refused(json!({ "action": "resize", "columns": "A", "size": 300 })).contains("255"));
    assert!(refused(json!({ "action": "hide", "rows": "1:5000" })).contains("at most"));
    assert!(refused(json!({ "action": "show", "rows": "1:9" })).contains("None of those"));
    assert!(refused(json!({ "action": "hide", "rows": "1", "size": 3 })).contains("resize"));
    assert!(refused(json!({ "action": "turn", "rows": "1" })).contains("\"insert\""));
}

#[test]
fn edit_sheets_adds_renames_moves_and_deletes() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "汇总!A1", "rows": [["=销售!D2"]] }),
    );
    let answer = edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "add", "name": "库存", "position": 1 }),
    );
    assert_eq!(
        answer["sheets"],
        json!([
            { "id": "ws3", "name": "库存", "added": true },
            { "id": "ws1", "name": "销售" },
            { "id": "ws2", "name": "汇总" },
        ])
    );
    edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "rename", "sheet": "销售", "name": "销售 2026" }),
    );
    assert_eq!(typed(&workbook, "汇总", "A1"), "='销售 2026'!D2");
    edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "move", "sheet": "库存", "position": 3 }),
    );
    edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "set_tab_color", "sheet": "库存", "color": "#00B050" }),
    );
    assert_eq!(
        workbook.sheets()[2].props().tab_color,
        Color::from_hex("#00B050")
    );
    edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "activate", "sheet": "库存" }),
    );
    assert_eq!(workbook.active(), SheetId(3));
    let answer = edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "delete", "sheet": "ws1" }),
    );
    assert_eq!(answer["new_errors"]["cells"][0]["shows"], "#REF!");
    edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "hide", "sheet": "库存" }),
    );
    let refused = |args: Value| refusal(&workbook, "edit_sheets", args);
    assert!(refused(json!({ "action": "delete", "sheet": "汇总" })).contains("only sheet shown"));
    assert!(refused(json!({ "action": "activate", "sheet": "库存" })).contains("hidden"));
    assert!(refused(json!({ "action": "delete" })).contains("`sheet` is required"));
    assert!(refused(json!({ "action": "add", "name": "a/b" })).contains("31 characters"));
    assert!(refused(json!({ "action": "add", "name": "汇总" })).contains("already"));
    assert!(refused(json!({ "action": "add", "position": 9 })).contains("from 1 to 3"));
    assert!(refused(json!({ "action": "hide", "sheet": "汇总", "name": "x" })).contains("`name`"));
}

#[test]
fn a_copied_sheet_has_all_that_the_sheet_has() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "F1", "rows": [["=SUM(销售!D2:D4)", "=汇总!A1"]] }),
    );
    for (tool, args) in [
        ("merge_cells", json!({ "range": "A6:B6" })),
        ("format_cells", json!({ "range": "A1:D1", "bold": true })),
        (
            "set_sheet_view",
            json!({ "frozen_rows": 1, "zoom_percent": 80 }),
        ),
        (
            "set_sheet_page_setup",
            json!({ "orientation": "landscape" }),
        ),
        (
            "edit_rows_columns",
            json!({ "action": "resize", "rows": "2", "size": 40 }),
        ),
        (
            "edit_rows_columns",
            json!({ "action": "resize", "columns": "B", "size": 20 }),
        ),
        (
            "set_filter",
            json!({ "range": "A1:D4", "columns": [{ "column": "A", "values": ["笔"] }] }),
        ),
    ] {
        edit(&mut workbook, tool, args);
    }
    let answer = edit(
        &mut workbook,
        "edit_sheets",
        json!({ "action": "copy", "sheet": "销售" }),
    );
    assert_eq!(answer["sheets"][1]["name"], "销售 (2)");
    let (from, copy) = (&workbook.sheets()[0], &workbook.sheets()[1]);
    let mut props = copy.props().clone();
    props.name = "销售".into();
    assert_eq!(&props, from.props());
    let cells: BTreeMap<_, _> = from.cells().collect();
    for (at, cell) in copy.cells() {
        if at != "F1".parse().unwrap() {
            assert_eq!(cells[&at], cell, "{at}");
        }
    }
    // Its own formulas work on the copy.
    assert_eq!(typed(&workbook, "销售 (2)", "F1"), "=SUM('销售 (2)'!D2:D4)");
}

#[test]
fn set_sheet_view_changes_only_what_is_given() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "set_sheet_view",
        json!({ "frozen_rows": 2, "frozen_columns": 1, "headings": false, "zoom_percent": 150 }),
    );
    assert_eq!(answer["gridlines"], true);
    let answer = edit(&mut workbook, "set_sheet_view", json!({ "frozen_rows": 0 }));
    assert_eq!(answer["frozen_columns"], 1);
    assert_eq!(answer["headings"], false);
    assert_eq!(answer["zoom_percent"], 150);
    assert_eq!(
        workbook.sheets()[0].props().frozen,
        Some(CellRef::new(0, 1))
    );
    edit(
        &mut workbook,
        "set_sheet_view",
        json!({ "frozen_columns": 0 }),
    );
    assert_eq!(workbook.sheets()[0].props().frozen, None);
    assert!(refusal(&workbook, "set_sheet_view", json!({})).contains("Nothing to change"));
    assert!(
        refusal(&workbook, "set_sheet_view", json!({ "zoom_percent": 5 })).contains("10 to 400")
    );
}

#[test]
fn set_sheet_page_setup_changes_only_what_is_given() {
    let mut workbook = sales();
    edit(
        &mut workbook,
        "set_sheet_page_setup",
        json!({ "paper": "A3", "orientation": "landscape", "fit_pages_wide": 1, "print_area": "A1:D4", "print_gridlines": true }),
    );
    let answer = edit(
        &mut workbook,
        "set_sheet_page_setup",
        json!({ "print_area": "" }),
    );
    assert_eq!(answer["paper"], "A3");
    assert_eq!(answer["print_area"], Value::Null);
    let page = &workbook.sheets()[0].props().page;
    assert_eq!(page.paper, Paper::A3);
    assert_eq!(page.scale, PageScale::FitTo { wide: 1, tall: 0 });
    edit(
        &mut workbook,
        "set_sheet_page_setup",
        json!({ "scale_percent": 90 }),
    );
    let refused = |args: Value| refusal(&workbook, "set_sheet_page_setup", args);
    assert!(refused(json!({})).contains("Nothing to change"));
    assert!(refused(json!({ "scale_percent": 90, "fit_pages_wide": 1 })).contains("either"));
    assert!(refused(json!({ "paper": "Tabloid" })).contains("\"A4\""));
    assert!(refused(json!({ "print_area": "汇总!A1" })).contains("on the sheet"));
}

#[test]
fn sort_cells_sorts_whole_rows_under_their_headings() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "sort_cells",
        json!({ "range": "A1:D4", "keys": [{ "by": "D", "descending": true }], "header": true }),
    );
    assert_eq!(answer["lines"], 3);
    let names: Vec<String> = ["A1", "A2", "A3", "A4"]
        .map(|at| shows(&workbook, at))
        .to_vec();
    assert_eq!(names, ["产品", "橡皮", "笔", "本子"]);
    assert_eq!(typed(&workbook, "销售", "D2"), "=B2*C2");

    let refused = |args: Value| refusal(&workbook, "sort_cells", args);
    assert!(refused(json!({ "range": "A1:D4", "keys": [{ "by": "A" }] })).contains("`header`"));
    assert!(refused(json!({ "range": "A1:D4", "keys": [], "header": true })).contains("`keys`"));
    assert!(
        refused(json!({ "range": "A1:D4", "keys": [{ "by": "F" }], "header": true }))
            .contains("not a column")
    );
    assert!(
        refused(json!({ "range": "A1:D4", "keys": [{ "by": "A", "asc": true }], "header": true }))
            .contains("Unknown `asc`")
    );
    assert!(
        refused(json!({ "range": "A1:D2", "keys": [{ "by": "A" }], "header": true }))
            .contains("two or more")
    );
    let mut merged = sales();
    edit(&mut merged, "merge_cells", json!({ "range": "A5:B5" }));
    assert!(
        refusal(
            &merged,
            "sort_cells",
            json!({ "range": "A1:D5", "keys": [{ "by": "A" }], "header": true })
        )
        .contains("A5:B5")
    );
}

#[test]
fn sort_cells_sorts_columns_by_a_row() {
    let mut workbook = book(&[&["", "乙", "甲"], &["量", "2", "1"]]);
    edit(
        &mut workbook,
        "sort_cells",
        json!({ "range": "A1:C2", "keys": [{ "by": "2" }], "header": true, "by_row": true }),
    );
    assert_eq!(shows(&workbook, "B1"), "甲");
    assert_eq!(shows(&workbook, "A2"), "量");
}

#[test]
fn set_filter_hides_the_rows_that_do_not_match() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "set_filter",
        json!({
            "range": "A1:D4",
            "columns": [{ "column": "C", "conditions": [{ "is": "greater", "value": "10" }, { "is": "less", "value": "100" }] }],
        }),
    );
    assert_eq!(
        answer,
        json!({ "sheet": "销售", "filter": "A1:D4", "filtered_columns": ["C"], "rows_shown": 1, "rows_hidden": 2 })
    );
    assert_eq!(
        read(&workbook, "read_cells", json!({}))["hidden_rows"],
        json!(["3:4"])
    );
    assert!(
        refusal(
            &workbook,
            "edit_rows_columns",
            json!({ "action": "show", "rows": "3:4" })
        )
        .contains("set_filter")
    );
    // A second column joins the first; a value no cell shows is told.
    let answer = edit(
        &mut workbook,
        "set_filter",
        json!({ "columns": [{ "column": "A", "values": ["笔", "钢笔"] }] }),
    );
    assert_eq!(answer["filtered_columns"], json!(["A", "C"]));
    assert_eq!(
        answer["values_not_found"],
        json!([{ "column": "A", "value": "钢笔" }])
    );
    let answer = edit(
        &mut workbook,
        "set_filter",
        json!({ "columns": [{ "column": "C" }] }),
    );
    assert_eq!(answer["filtered_columns"], json!(["A"]));
    let answer = edit(&mut workbook, "set_filter", json!({ "action": "clear" }));
    assert_eq!(answer["rows_hidden"], 0);
    let same = edit(&mut workbook, "set_filter", json!({ "action": "reapply" }));
    assert_eq!(same["changed"], false);
    edit(&mut workbook, "set_filter", json!({ "action": "remove" }));
    assert!(workbook.sheets()[0].props().filter.is_none());

    let refused = |args: Value| refusal(&workbook, "set_filter", args);
    assert!(refused(json!({ "action": "clear" })).contains("has no filter"));
    assert!(refused(json!({ "range": "A1:D1" })).contains("headings"));
    assert!(
        refused(json!({ "range": "A1:D4", "columns": [{ "column": "Z", "values": ["x"] }] }))
            .contains("not a column")
    );
    assert!(
        refused(json!({ "range": "A1:D4", "columns": [{ "column": "A", "values": ["x"], "conditions": [] }] }))
            .contains("either")
    );
    assert!(
        refused(json!({ "range": "A1:D4", "columns": [{ "column": "A", "conditions": [{ "is": "equal", "value": "*a*a*a*" }] }] }))
            .contains("two *")
    );
}

#[test]
fn define_name_names_ranges_and_deletes_names() {
    let mut workbook = sales();
    let answer = edit(
        &mut workbook,
        "define_name",
        json!({ "name": "金额", "refers_to": "D2:D4" }),
    );
    assert_eq!(answer["refers_to"], "=销售!$D$2:$D$4");
    edit(
        &mut workbook,
        "define_name",
        json!({ "name": "税率", "refers_to": "=0.13" }),
    );
    let answer = edit(
        &mut workbook,
        "set_cells",
        json!({ "cell": "汇总!A1", "rows": [["=SUM(金额)*税率"]] }),
    );
    assert_eq!(answer["results"]["A1"], "41.08");
    let answer = edit(
        &mut workbook,
        "define_name",
        json!({ "name": "税率", "refers_to": "" }),
    );
    assert_eq!(answer["deleted"], "税率");
    assert_eq!(answer["new_errors"]["cells"][0]["shows"], "#NAME?");
    let refused = |args: Value| refusal(&workbook, "define_name", args);
    assert!(refused(json!({ "name": "A1", "refers_to": "D2" })).contains("cannot be a name"));
    assert!(refused(json!({ "name": "无", "refers_to": "" })).contains("金额"));
    assert!(refused(json!({ "name": "x_y", "refers_to": "SUM(" })).contains("not valid"));
    assert!(refused(json!({ "name": "x_y", "refers_to": "库存!A1" })).contains("库存"));
}

/// Calls that work, one for each tool, to try odd arguments on.
fn working_calls() -> BTreeMap<&'static str, Value> {
    BTreeMap::from([
        ("get_workbook", json!({})),
        ("analyze_range", json!({"range":"A1:D4","header":true})),
        (
            "create_chart",
            json!({"range":"A1:B4","kind":"column","anchor":"F1"}),
        ),
        ("read_cells", json!({ "range": "A1:D4" })),
        ("find_cells", json!({ "query": "笔" })),
        ("get_selected_cells", json!({})),
        ("set_cells", json!({ "cell": "A1", "rows": [["x"]] })),
        ("replace_in_cells", json!({ "find": "笔", "replace": "x" })),
        ("clear_cells", json!({ "range": "A1" })),
        ("fill_cells", json!({ "from": "B2", "to": "B2:B9" })),
        ("copy_cells", json!({ "from": "A1:B2", "to": "F1" })),
        ("move_cells", json!({ "from": "A1:B2", "to": "F1" })),
        ("format_cells", json!({ "range": "A1", "bold": true })),
        ("merge_cells", json!({ "range": "F1:G1" })),
        ("edit_rows_columns", json!({ "action": "insert" })),
        ("edit_sheets", json!({ "action": "copy", "sheet": "销售" })),
        ("set_sheet_view", json!({ "frozen_rows": 1 })),
        ("set_sheet_page_setup", json!({ "paper": "A3" })),
        (
            "sort_cells",
            json!({ "range": "A1:D4", "keys": [{ "by": "A" }], "header": true }),
        ),
        (
            "set_filter",
            json!({ "range": "A1:D4", "columns": [{ "column": "A", "values": ["笔"] }] }),
        ),
        ("define_name", json!({ "name": "x_y", "refers_to": "A1" })),
        ("undo", json!({})),
        ("export_pdf", json!({ "path": "x.pdf" })),
    ])
}

/// Checks that a workbook comes back from a .kns file as it was, and with
/// its cells from an .xlsx file.
fn assert_saves(workbook: &Workbook, what: &str) {
    let saved = |format| {
        let bytes = export(format, workbook).unwrap();
        import(format, &bytes, "").unwrap().workbook
    };
    assert_eq!(saved(WorkbookFormat::Native), *workbook, "{what}");
    let opened = saved(WorkbookFormat::Xlsx);
    assert_eq!(opened.sheets().len(), workbook.sheets().len(), "{what}");
    for (new, old) in opened.sheets().iter().zip(workbook.sheets()) {
        assert_eq!(new.name(), old.name(), "{what}");
        // XML has no way to write most control characters.
        let texts = |sheet: &kernova_sheet::Sheet| -> Vec<(CellRef, String)> {
            sheet
                .cells()
                .map(|(at, cell)| (at, format!("{:?}", cell.content)))
                .map(|(at, text)| (at, text.replace("\\0", "").replace("\\u{7}", "")))
                .collect()
        };
        assert_eq!(texts(new), texts(old), "{what}");
    }
}

#[test]
fn no_argument_breaks_a_tool() {
    let odd = [
        json!(null),
        json!(true),
        json!(0),
        json!(-1),
        json!(1e308),
        json!(-0.0),
        json!(0.1),
        json!(u64::MAX),
        json!(i64::MIN),
        json!(""),
        json!(" "),
        json!("A"),
        json!("1"),
        json!("1:1"),
        json!("A:A"),
        json!("A:XFD"),
        json!("1:1048576"),
        json!("A1:XFD1048576"),
        json!("XFD1048576"),
        json!("ZZZZ99"),
        json!("D4:A1"),
        json!("A1,,B2"),
        json!("''!A1"),
        json!("'销售'!A1"),
        json!("销售"),
        json!("汇总"),
        json!("=1/0"),
        json!("=销售!A1"),
        json!("NaN"),
        json!("inf"),
        json!("\u{0}\u{7}\n"),
        json!("𝄞é"),
        json!([]),
        json!([[]]),
        json!([null]),
        json!([[null, 1, "=A1"], ["=B1"]]),
        json!(["all", "inside"]),
        json!([{}]),
        json!([{ "by": "A" }, { "by": "A" }]),
        json!([{ "column": "A", "conditions": [{ "is": "contains", "value": "~" }] }]),
        json!([{ "column": "B", "values": [""] }]),
        json!({}),
    ];
    let mut workbook = sales();
    edit(&mut workbook, "merge_cells", json!({ "range": "A8:C9" }));
    edit(&mut workbook, "set_filter", json!({ "range": "A1:D4" }));
    let calls = working_calls();
    let mut worked = 0;
    // Without those that open and save files, which nothing here does.
    let tools = tools_for::<Workbook>().filter(|tool| tool.reach() != Reach::Headless);
    for tool in tools {
        let call = &calls[tool.name()];
        let schema = tool.schema();
        let properties = schema["properties"].as_object().unwrap();
        // Each argument on its own, and each word of an enum with it.
        let actions: Vec<Value> = properties
            .get("action")
            .and_then(|action| action["enum"].as_array())
            .cloned()
            .unwrap_or_else(|| vec![Value::Null]);
        for name in properties.keys() {
            // Saving every result would take long; one for each argument does.
            let mut last = None;
            for action in &actions {
                let words = properties[name]["enum"].as_array().cloned();
                for value in odd.iter().chain(words.iter().flatten()) {
                    let mut args = call.clone();
                    if !action.is_null() {
                        args["action"] = action.clone();
                    }
                    args[name.as_str()] = value.clone();
                    if let Ok(Prepared::Edit(edit)) = prepare(tool.name(), &args, &open(&workbook))
                    {
                        let mut copy = workbook.clone();
                        let made = copy.edit(Origin::Mcp, |tx| edit.apply(tx));
                        assert!(made.is_ok(), "{} {args}: {made:?}", tool.name());
                        last = Some(copy);
                        worked += 1;
                    }
                }
            }
            if let Some(copy) = last {
                assert_saves(&copy, &format!("{} {name}", tool.name()));
            }
        }
    }
    assert!(worked > 100, "{worked}");
}

#[test]
fn summarize_mixed_cells_and_make_a_linked_chart() {
    let mut b = book(&[
        &["月", "金额", "备注"],
        &["一", "10", "=1/0"],
        &["二", "20", ""],
        &["三", "30", "已报销"],
    ]);
    let stats = read(&b, "analyze_range", json!({"range":"A1:C4","header":true}));
    let numbers = &stats["columns"][1];
    assert_eq!(numbers["sum"], 60.);
    assert_eq!(numbers["mean"], 20.);
    assert_eq!(numbers["sample_stddev"], 10.);
    assert_eq!(stats["columns"][2]["blank"], 1);
    assert_eq!(stats["columns"][2]["errors"], 1);
    let made = edit(
        &mut b,
        "create_chart",
        json!({"range":"A1:B4","kind":"line","anchor":"E2"}),
    );
    assert_eq!(made["kind"], "line");
    assert!(b.sheets()[0].objects()[0].chart().is_some());
}

#[test]
fn chart_ranges_trim_the_sheet_tail_and_refuse_off_grid_objects() {
    let mut book = sales();
    for anchor in ["XFD1048576", "XFD1", "A1048576"] {
        let args = json!({"range":"A1:D4","kind":"column","anchor":anchor});
        assert!(prepare("create_chart", &args, &open(&book)).is_err());
    }
    let args = json!({"range":"A:B","kind":"column","anchor":"F1"});
    let reply = edit(&mut book, "create_chart", args);
    assert_eq!(reply["range"], "A1:B4");
    assert_saves(&book, "linked chart from two columns");
}
