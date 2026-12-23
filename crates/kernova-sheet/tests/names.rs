//! 定义的名称: names formulas can use, kept as their sheets and rows
//! move.

use kernova_sheet::{
    Cell, CellContent, CellRef, History, Origin, SheetProps, Value, Workbook, is_valid_name,
};

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn sales() -> (Workbook, kernova_sheet::SheetId) {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        tx.rename_sheet(sheet, "销售")?;
        for (row, value) in ["1200", "860", "640", "1530"].iter().enumerate() {
            tx.set_input(sheet, CellRef::new(row as u32 + 1, 1), value)?;
        }
        Ok(())
    })
    .unwrap();
    (wb, sheet)
}

#[test]
fn names_follow_excels_rules() {
    for good in [
        "一月", "Sales", "_total", "\\x", "a.b", "AB", "XFE1", "RC2x",
    ] {
        assert!(is_valid_name(good), "{good}");
    }
    for bad in [
        "", "1a", "A1", "$A$1", "R1C1", "R1C", "R", "c", "TRUE", "a b", "a-b", "R2",
    ] {
        assert!(!is_valid_name(bad), "{bad}");
    }
}

#[test]
fn a_name_stands_for_its_cells_in_formulas_and_undoes() {
    let (mut wb, sheet) = sales();
    let mut history = History::default();
    let ((), tx) = wb
        .edit(Origin::User, |tx| {
            tx.define_name("一月", Some("=$B$2:$B$5"), sheet)?;
            tx.set_input(sheet, at("D1"), "=SUM(一月)")
        })
        .unwrap();
    history.record(tx);
    assert_eq!(wb.value(sheet, at("D1")), Value::Number(4230.));
    // Without a sheet, the reference is taken to be on the sheet given.
    assert_eq!(wb.defined_name("一月").unwrap().refers_to, "销售!$B$2:$B$5");
    assert_eq!(
        wb.name_range("一月"),
        Some((sheet, "B2:B5".parse().unwrap()))
    );
    history.undo(&mut wb).unwrap();
    assert!(wb.defined_name("一月").is_none());
    history.redo(&mut wb).unwrap();
    assert_eq!(wb.value(sheet, at("D1")), Value::Number(4230.));
    // Gone, the formula gives #NAME?, as in Excel.
    wb.edit(Origin::User, |tx| tx.define_name("一月", None, sheet))
        .unwrap();
    assert_eq!(
        wb.value(sheet, at("D1")),
        Value::Error(kernova_sheet::CellError::Name)
    );
}

#[test]
fn names_move_with_rows_and_follow_a_renamed_or_deleted_sheet() {
    let (mut wb, sheet) = sales();
    wb.edit(Origin::User, |tx| {
        tx.define_name("一月", Some("$B$2:$B$5"), sheet)?;
        tx.define_name("自己", Some("自己+1"), sheet)?;
        tx.set_input(sheet, at("D1"), "=自己")?;
        tx.insert_rows(sheet, 0, 2)
    })
    .unwrap();
    assert_eq!(wb.defined_name("一月").unwrap().refers_to, "销售!$B$4:$B$7");
    // A name that refers to itself gives #NAME? rather than going round.
    assert_eq!(
        wb.value(sheet, at("D3")),
        Value::Error(kernova_sheet::CellError::Name)
    );
    wb.edit(Origin::User, |tx| tx.rename_sheet(sheet, "全年"))
        .unwrap();
    assert_eq!(wb.defined_name("一月").unwrap().refers_to, "全年!$B$4:$B$7");
    let (other, _) = wb
        .edit(Origin::User, |tx| tx.add_sheet(Some("别的"), None))
        .unwrap();
    wb.edit(Origin::User, |tx| tx.delete_sheet(sheet)).unwrap();
    assert_eq!(wb.defined_name("一月").unwrap().refers_to, "#REF!");
    let refused = wb.edit(Origin::User, |tx| tx.define_name("A1", Some("1"), other));
    assert!(refused.is_err());
}

#[test]
fn names_go_into_kernovas_json_and_back() {
    let (mut wb, sheet) = sales();
    wb.edit(Origin::User, |tx| {
        tx.define_name("一月", Some("$B$2:$B$5"), sheet)?;
        tx.set_input(sheet, at("D1"), "=SUM(一月)")
    })
    .unwrap();
    let json = serde_json::to_string(&wb).unwrap();
    let back: Workbook = serde_json::from_str(&json).unwrap();
    assert_eq!(back, wb);
    assert_eq!(back.value(sheet, at("D1")), Value::Number(4230.));
}

/// A name may refer to the column of a table, which Kernova cannot read yet:
/// what uses it keeps the value the file has, as what uses the column by
/// itself does.
#[test]
fn names_kernova_cannot_read_keep_what_the_file_has() {
    let mut builder = Workbook::builder();
    assert!(builder.name("支出", "SUM(表1[金额])"));
    assert!(builder.name("加一成", "支出*1.1"));
    let formula = |text: &str, cached: f64| Cell {
        content: CellContent::Formula {
            text: text.into(),
            cached: Value::Number(cached),
            fills: None,
        },
        ..Cell::default()
    };
    let cells = [
        (at("A1"), formula("支出", 2336.0)),
        (at("A2"), formula("加一成/2", 1284.8)),
        (at("A3"), formula("A1+1", 0.0)),
        (at("A4"), formula("IF(FALSE,支出,7)", 0.0)),
    ];
    let props = SheetProps {
        name: "表".into(),
        ..SheetProps::default()
    };
    builder.sheet(props, cells);
    let mut wb = builder.build();
    let sheet = wb.active();
    wb.recalculate();
    let shown = |wb: &Workbook| ["A1", "A2", "A3", "A4"].map(|cell| wb.display(sheet, at(cell)));
    assert_eq!(shown(&wb), ["2336", "1284.8", "2337", "7"]);
    // One typed has nothing to keep.
    wb.edit(Origin::User, |tx| tx.set_input(sheet, at("B1"), "=加一成"))
        .unwrap();
    assert_eq!(wb.display(sheet, at("B1")), "#NAME?");
    assert_eq!(shown(&wb), ["2336", "1284.8", "2337", "7"]);
    // Once the name refers to cells, all of them are worked out.
    wb.edit(Origin::User, |tx| {
        tx.set_input(sheet, at("C1"), "10")?;
        tx.define_name("支出", Some("=$C$1"), sheet)
    })
    .unwrap();
    assert_eq!(shown(&wb), ["10", "5.5", "11", "7"]);
    assert_eq!(wb.display(sheet, at("B1")), "11");
}
