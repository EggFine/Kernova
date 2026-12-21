//! Undoable edits: reference adjustment, sheets, undo and redo, CSV and
//! Kernova's JSON.

use kernova_sheet::csv::{export_csv, import_csv};
use kernova_sheet::{
    CellError, CellRange, CellRef, EditError, History, Origin, SheetId, Value, Workbook,
};

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn range(text: &str) -> CellRange {
    text.parse().unwrap()
}

fn formula(wb: &Workbook, sheet: SheetId, place: &str) -> String {
    wb.sheet(sheet)
        .unwrap()
        .cell(at(place))
        .and_then(|c| c.formula_text())
        .unwrap_or("")
        .to_owned()
}

/// Makes an edit, records it, and checks that undo gives back the
/// workbook as it was and redo the workbook as the edit left it.
fn edit_and_check(
    wb: &mut Workbook,
    f: impl FnOnce(&mut kernova_sheet::Tx<'_>) -> Result<(), EditError>,
) {
    let before = wb.clone();
    let mut history = History::default();
    let ((), transaction) = wb.edit(Origin::User, f).unwrap();
    history.record(transaction);
    let after = wb.clone();
    history.undo(wb).unwrap();
    assert_eq!(*wb, before, "undo is exact");
    history.redo(wb).unwrap();
    assert_eq!(*wb, after, "redo is exact");
}

fn sample() -> (Workbook, SheetId, SheetId) {
    let mut wb = Workbook::new();
    let first = wb.sheets()[0].id();
    let ((), _) = wb
        .edit(Origin::User, |tx| {
            for (i, v) in ["1", "2", "3", "4", "5"].iter().enumerate() {
                tx.set_input(first, CellRef::new(i as u32, 0), v)?;
            }
            tx.set_input(first, at("B1"), "=SUM(A1:A5)")?;
            tx.set_input(first, at("B2"), "=A3*2")?;
            tx.set_input(first, at("B3"), "=$A$5+A:A")?;
            tx.set_input(first, at("B4"), "=SUM(3:4)")?;
            Ok(())
        })
        .unwrap();
    let (second, _) = wb
        .edit(Origin::User, |tx| {
            let second = tx.add_sheet(Some("Other"), None)?;
            tx.set_input(second, at("A1"), "=Sheet1!A3+Sheet1!A1:A2")?;
            tx.set_input(second, at("A2"), "=SUM(Sheet1!A2:A4)")?;
            tx.set_input(second, at("A3"), "=A1")?;
            Ok(second)
        })
        .unwrap();
    (wb, first, second)
}

#[test]
fn inserting_rows_moves_cells_and_references() {
    let (mut wb, first, second) = sample();
    edit_and_check(&mut wb, |tx| tx.insert_rows(first, 1, 2));
    assert_eq!(wb.value(first, at("A4")), Value::Number(2.0));
    assert_eq!(formula(&wb, first, "B1"), "SUM(A1:A7)");
    assert_eq!(formula(&wb, first, "B4"), "A5*2");
    assert_eq!(formula(&wb, first, "B5"), "$A$7+A:A");
    assert_eq!(formula(&wb, first, "B6"), "SUM(5:6)");
    assert_eq!(formula(&wb, second, "A1"), "Sheet1!A5+Sheet1!A1:A4");
    assert_eq!(formula(&wb, second, "A2"), "SUM(Sheet1!A4:A6)");
    // References on the other sheet to itself do not move.
    assert_eq!(formula(&wb, second, "A3"), "A1");
    assert_eq!(wb.value(first, at("B1")), Value::Number(15.0));
}

#[test]
fn deleting_rows_shrinks_ranges_and_breaks_references() {
    let (mut wb, first, second) = sample();
    edit_and_check(&mut wb, |tx| tx.delete_rows(first, 2, 1));
    assert_eq!(formula(&wb, first, "B1"), "SUM(A1:A4)");
    assert_eq!(formula(&wb, first, "B2"), "#REF!*2");
    assert_eq!(wb.value(first, at("B2")), Value::Error(CellError::Ref));
    assert_eq!(formula(&wb, first, "B3"), "SUM(3:3)");
    assert_eq!(formula(&wb, second, "A1"), "#REF!+Sheet1!A1:A2");
    assert_eq!(formula(&wb, second, "A2"), "SUM(Sheet1!A2:A3)");
    assert_eq!(wb.value(first, at("B1")), Value::Number(12.0));
}

#[test]
fn inserting_and_deleting_columns() {
    let (mut wb, first, second) = sample();
    edit_and_check(&mut wb, |tx| tx.insert_columns(first, 0, 1));
    assert_eq!(formula(&wb, first, "C1"), "SUM(B1:B5)");
    assert_eq!(formula(&wb, first, "C3"), "$B$5+B:B");
    assert_eq!(formula(&wb, second, "A1"), "Sheet1!B3+Sheet1!B1:B2");
    edit_and_check(&mut wb, |tx| tx.delete_columns(first, 1, 1));
    assert_eq!(formula(&wb, first, "B1"), "SUM(#REF!)");
    assert_eq!(formula(&wb, first, "B3"), "#REF!+#REF!");
}

#[test]
fn merges_and_sizes_move_with_rows() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        tx.merge(sheet, range("A3:B4"))?;
        tx.set_row_height(sheet, 3, Some(30.0))?;
        tx.set_column_width(sheet, 1, Some(20.0))
    })
    .unwrap();
    edit_and_check(&mut wb, |tx| tx.insert_rows(sheet, 0, 1));
    let props = wb.sheets()[0].props();
    assert_eq!(props.merges, vec![range("A4:B5")]);
    assert_eq!(props.rows.get(&4), Some(&30.0));
    edit_and_check(&mut wb, |tx| tx.delete_rows(sheet, 3, 1));
    assert_eq!(wb.sheets()[0].props().merges, vec![range("A4:B4")]);
    edit_and_check(&mut wb, |tx| tx.delete_columns(sheet, 0, 1));
    assert!(wb.sheets()[0].props().merges.is_empty());
}

#[test]
fn renaming_a_sheet_rewrites_references() {
    let (mut wb, first, second) = sample();
    edit_and_check(&mut wb, |tx| tx.rename_sheet(first, "销售 2024"));
    assert_eq!(
        formula(&wb, second, "A1"),
        "'销售 2024'!A3+'销售 2024'!A1:A2"
    );
    assert_eq!(wb.value(second, at("A2")), Value::Number(9.0));
    // Names are checked as Excel does.
    for bad in ["", "a/b", "x[1]", "'quoted", &"长".repeat(32)] {
        let result = wb.edit(Origin::User, |tx| tx.rename_sheet(first, bad));
        assert!(
            matches!(result, Err(EditError::InvalidSheetName(_))),
            "{bad}"
        );
    }
    let result = wb.edit(Origin::User, |tx| tx.rename_sheet(first, "OTHER"));
    assert!(matches!(result, Err(EditError::DuplicateSheetName(_))));
    // Only the case changes: allowed.
    edit_and_check(&mut wb, |tx| tx.rename_sheet(second, "OTHER"));
}

#[test]
fn deleting_and_moving_sheets() {
    let (mut wb, first, second) = sample();
    edit_and_check(&mut wb, |tx| tx.move_sheet(second, 0));
    assert_eq!(wb.sheets()[0].id(), second);
    edit_and_check(&mut wb, |tx| tx.delete_sheet(first));
    assert_eq!(formula(&wb, second, "A1"), "#REF!+#REF!");
    assert_eq!(wb.sheets().len(), 1);
    assert_eq!(wb.active(), second);
    let result = wb.edit(Origin::User, |tx| tx.delete_sheet(second));
    assert_eq!(result.unwrap_err(), EditError::LastSheet);
    let result = wb.edit(Origin::User, |tx| tx.set_sheet_hidden(second, true));
    assert_eq!(result.unwrap_err(), EditError::LastVisibleSheet);
}

#[test]
fn failed_edits_change_nothing() {
    let (mut wb, first, _) = sample();
    let before = wb.clone();
    let result = wb.edit(Origin::User, |tx| {
        tx.set_input(first, at("C1"), "hello")?;
        tx.insert_rows(first, 0, 1)?;
        tx.set_input(first, at("C2"), "=SUM(1")
    });
    assert!(matches!(result, Err(EditError::InvalidFormula(_))));
    assert_eq!(wb, before);
    let result = wb.edit(Origin::User, |tx| tx.set_input(SheetId(99), at("A1"), "1"));
    assert_eq!(result.unwrap_err(), EditError::SheetNotFound(SheetId(99)));
    let result = wb.edit(Origin::User, |tx| {
        tx.set_input(first, CellRef::new(2_000_000, 0), "1")
    });
    assert!(matches!(result, Err(EditError::OutOfRange(_))));
    // Pushing a cell off the last row is refused.
    wb.edit(Origin::User, |tx| {
        tx.set_input(first, CellRef::new(1_048_575, 0), "x")
    })
    .unwrap();
    let before = wb.clone();
    assert!(
        wb.edit(Origin::User, |tx| tx.insert_rows(first, 0, 1))
            .is_err()
    );
    assert_eq!(wb, before);
}

#[test]
fn typed_input_sets_formats() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    edit_and_check(&mut wb, |tx| {
        tx.set_input(sheet, at("A1"), "50%")?;
        tx.set_input(sheet, at("A2"), "1,234.5")?;
        tx.set_input(sheet, at("A3"), "2024-01-15")?;
        tx.set_input(sheet, at("A4"), "=a1*2")?;
        tx.set_input(sheet, at("A5"), "'=not a formula")
    });
    assert_eq!(wb.display(sheet, at("A1")), "50%");
    assert_eq!(wb.display(sheet, at("A2")), "1,234.50");
    assert_eq!(wb.display(sheet, at("A3")), "2024-01-15");
    assert_eq!(formula(&wb, sheet, "A4"), "A1*2");
    assert_eq!(wb.display(sheet, at("A4")), "1");
    assert_eq!(
        wb.value(sheet, at("A5")),
        Value::Text("=not a formula".into())
    );
}

#[test]
fn fill_and_copy_move_relative_references() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        for row in 0..5u32 {
            tx.set_value(
                sheet,
                CellRef::new(row, 0),
                Value::Number(f64::from(row + 1)),
            )?;
        }
        tx.set_input(sheet, at("B1"), "=A1*$A$1+A$1")
    })
    .unwrap();
    edit_and_check(&mut wb, |tx| tx.fill(sheet, range("B1"), range("B1:C5")));
    assert_eq!(formula(&wb, sheet, "B3"), "A3*$A$1+A$1");
    assert_eq!(formula(&wb, sheet, "C2"), "B2*$A$1+B$1");
    assert_eq!(wb.value(sheet, at("B5")), Value::Number(6.0));
    edit_and_check(&mut wb, |tx| {
        tx.copy_range(sheet, range("B1:B2"), sheet, at("A1"))
    });
    assert_eq!(formula(&wb, sheet, "A1"), "#REF!*$A$1+#REF!");
}

#[test]
fn styles_merges_and_layout_undo() {
    let (mut wb, first, _) = sample();
    edit_and_check(&mut wb, |tx| {
        tx.update_style(first, range("A1:B2"), |style| style.bold = true)?;
        tx.update_style(first, range("A:A"), |style| style.italic = true)?;
        tx.merge(first, range("C1:D2"))?;
        tx.freeze(first, Some(at("B2")))?;
        tx.set_tab_color(first, Some(kernova_sheet::Color::rgb(255, 0, 0)))?;
        tx.set_column_width(first, 2, Some(30.0))
    });
    assert!(wb.cell_style(first, at("A1")).bold);
    assert!(wb.cell_style(first, at("A1")).italic);
    assert!(!wb.cell_style(first, at("B3")).bold);
    assert_eq!(wb.sheets()[0].props().frozen, Some(at("B2")));
    edit_and_check(&mut wb, |tx| tx.clear(first, range("A1:A2")));
    assert_eq!(wb.value(first, at("A1")), Value::Empty);
    assert_eq!(wb.value(first, at("B1")), Value::Number(12.0));
}

#[test]
fn json_round_trip() {
    let (wb, _, _) = sample();
    let json = serde_json::to_string(&wb).unwrap();
    let back: Workbook = serde_json::from_str(&json).unwrap();
    assert_eq!(back, wb);
    let broken = json.replace("\"Other\"", "\"Sheet1\"");
    assert!(serde_json::from_str::<Workbook>(&broken).is_err());
}

#[test]
fn csv_round_trip() {
    let text = "\u{feff}name,qty,price\r\n苹果,3,\"1,234.5\"\r\n\"say \"\"hi\"\"\",50%,=1+1\r\n\"two\nlines\",TRUE,\r\n";
    let wb = import_csv(text.as_bytes(), "data").unwrap();
    let sheet = wb.sheets()[0].id();
    assert_eq!(wb.sheets()[0].name(), "data");
    assert_eq!(wb.value(sheet, at("A2")), Value::Text("苹果".into()));
    assert_eq!(wb.value(sheet, at("B2")), Value::Number(3.0));
    assert_eq!(wb.value(sheet, at("C2")), Value::Number(1234.5));
    assert_eq!(wb.value(sheet, at("B3")), Value::Number(0.5));
    assert_eq!(wb.value(sheet, at("C3")), Value::Text("=1+1".into()));
    assert_eq!(wb.value(sheet, at("A4")), Value::Text("two\nlines".into()));
    assert_eq!(wb.value(sheet, at("B4")), Value::Bool(true));
    let out = export_csv(&wb, sheet).unwrap();
    assert_eq!(
        out,
        "name,qty,price\r\n苹果,3,\"1,234.50\"\r\n\"say \"\"hi\"\"\",50%,=1+1\r\n\"two\nlines\",TRUE,\r\n"
    );
    // Semicolons and tabs are detected.
    let wb = import_csv(b"a;b;c\n1;2;3", "x").unwrap();
    assert_eq!(wb.value(wb.sheets()[0].id(), at("C2")), Value::Number(3.0));
    let wb = import_csv(b"a\tb\n1\t2", "x").unwrap();
    assert_eq!(wb.value(wb.sheets()[0].id(), at("B2")), Value::Number(2.0));
    assert!(import_csv(&[0xB0, 0xA1, 0x2C], "x").is_err());
}
