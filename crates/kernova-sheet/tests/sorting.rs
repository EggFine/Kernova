//! 排序和筛选: sorting lines with their formats and formulas, and the
//! conditions of 自动筛选 hiding rows until they are applied again.

use kernova_sheet::{CellRange, CellRef};
use kernova_sheet::{
    ColumnFilter, Condition, EditError, FilterOp, History, Origin, SheetId, SortKey, SortOptions,
    Value, Workbook,
};

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn range(text: &str) -> CellRange {
    text.parse().unwrap()
}

/// Makes an edit, and checks that undo and redo give back exactly the
/// workbook before and after it.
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

/// 产品, 一月, 二月, 合计 over four fruits, 合计 a formula on its row.
fn fruit() -> (Workbook, SheetId) {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    let rows = [
        ["产品", "一月", "二月"],
        ["苹果", "1200", "1350"],
        ["香蕉", "860", "920"],
        ["橙子", "640", "700"],
        ["葡萄", "1530", "1490"],
    ];
    wb.edit(Origin::User, |tx| {
        for (r, row) in rows.iter().enumerate() {
            for (c, text) in row.iter().enumerate() {
                tx.set_input(sheet, CellRef::new(r as u32, c as u32), text)?;
            }
        }
        tx.set_input(sheet, at("D1"), "合计")?;
        for r in 2..=5 {
            tx.set_input(sheet, at(&format!("D{r}")), &format!("=B{r}+C{r}"))?;
        }
        let bold = kernova_sheet::CellStyle {
            bold: true,
            ..Default::default()
        };
        tx.set_style(sheet, range("A3"), bold)
    })
    .unwrap();
    (wb, sheet)
}

fn column(wb: &Workbook, sheet: SheetId, col: &str) -> Vec<String> {
    (1..=5)
        .map(|row| wb.display(sheet, at(&format!("{col}{row}"))))
        .collect()
}

fn by(line: u32, descending: bool) -> SortOptions {
    SortOptions {
        keys: vec![SortKey { line, descending }],
        header: true,
        ..SortOptions::default()
    }
}

#[test]
fn sorting_moves_whole_rows_with_their_formats_and_formulas() {
    let (mut wb, sheet) = fruit();
    edit_and_check(&mut wb, |tx| tx.sort(sheet, range("A1:D5"), &by(1, true)));
    assert_eq!(
        column(&wb, sheet, "A"),
        ["产品", "葡萄", "苹果", "香蕉", "橙子"]
    );
    assert_eq!(
        column(&wb, sheet, "D"),
        ["合计", "3020", "2550", "1780", "1340"]
    );
    let formula = |place| {
        wb.sheet(sheet)
            .unwrap()
            .cell(at(place))
            .and_then(|cell| cell.formula_text())
            .unwrap_or("")
            .to_owned()
    };
    assert_eq!(formula("D2"), "B2+C2", "a row's formula keeps to its row");
    // 香蕉 was bold, and its format went with it to row 4.
    assert!(wb.cell_style(sheet, at("A4")).bold);
    assert!(!wb.cell_style(sheet, at("A3")).bold);
    // Without 数据包含标题 the headings sort too: text after numbers.
    let mut options = by(1, false);
    options.header = false;
    wb.edit(Origin::User, |tx| tx.sort(sheet, range("A1:D5"), &options))
        .unwrap();
    assert_eq!(
        column(&wb, sheet, "B"),
        ["640", "860", "1200", "1530", "一月"]
    );
}

#[test]
fn ties_go_by_the_next_key_and_left_to_right_sorts_columns() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        for (r, (a, b)) in [("b", "2"), ("a", "9"), ("b", "1"), ("", "5"), ("A", "3")]
            .iter()
            .enumerate()
        {
            tx.set_input(sheet, CellRef::new(r as u32, 0), a)?;
            tx.set_input(sheet, CellRef::new(r as u32, 1), b)?;
        }
        Ok(())
    })
    .unwrap();
    let options = SortOptions {
        keys: vec![
            SortKey {
                line: 0,
                descending: false,
            },
            SortKey {
                line: 1,
                descending: true,
            },
        ],
        ..SortOptions::default()
    };
    wb.edit(Origin::User, |tx| tx.sort(sheet, range("A1:B5"), &options))
        .unwrap();
    let rows: Vec<(String, String)> = (0..5)
        .map(|r| {
            (
                wb.display(sheet, CellRef::new(r, 0)),
                wb.display(sheet, CellRef::new(r, 1)),
            )
        })
        .collect();
    let rows: Vec<(&str, &str)> = rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    // a and A are the same letter; the blank goes last.
    assert_eq!(
        rows,
        [("a", "9"), ("A", "3"), ("b", "2"), ("b", "1"), ("", "5")]
    );
    // 按行排序: the columns of row 1 in order.
    let across = SortOptions {
        keys: vec![SortKey {
            line: 0,
            descending: false,
        }],
        left_to_right: true,
        ..SortOptions::default()
    };
    wb.edit(Origin::User, |tx| {
        tx.set_input(sheet, at("D1"), "3")?;
        tx.set_input(sheet, at("E1"), "1")?;
        tx.set_input(sheet, at("F1"), "2")?;
        tx.set_input(sheet, at("F2"), "x")?;
        tx.sort(sheet, range("D1:F2"), &across)
    })
    .unwrap();
    assert_eq!(wb.display(sheet, at("D1")), "1");
    assert_eq!(wb.display(sheet, at("E1")), "2");
    assert_eq!(wb.display(sheet, at("E2")), "x");
}

#[test]
fn sorting_refuses_merged_cells_and_keys_outside_the_range() {
    let (mut wb, sheet) = fruit();
    wb.edit(Origin::User, |tx| tx.merge(sheet, range("B2:C2")))
        .unwrap();
    let before = wb.clone();
    assert!(
        wb.edit(Origin::User, |tx| tx.sort(
            sheet,
            range("A1:D5"),
            &by(1, false)
        ))
        .is_err()
    );
    assert!(
        wb.edit(Origin::User, |tx| tx.sort(
            sheet,
            range("A3:D5"),
            &by(7, false)
        ))
        .is_err()
    );
    assert_eq!(wb, before);
}

fn shown_rows(wb: &Workbook, sheet: SheetId) -> Vec<u32> {
    (1..5)
        .filter(|row| !wb.sheet(sheet).unwrap().filtered_out(*row))
        .collect()
}

#[test]
fn a_filter_hides_rows_until_it_is_applied_again() {
    let (mut wb, sheet) = fruit();
    edit_and_check(&mut wb, |tx| {
        tx.set_auto_filter(sheet, Some(range("A1:D5")))
    });
    edit_and_check(&mut wb, |tx| {
        tx.filter_column(
            sheet,
            0,
            Some(ColumnFilter::Values {
                texts: ["苹果".to_owned(), "葡萄".to_owned()].into(),
                blanks: false,
            }),
        )
    });
    assert_eq!(shown_rows(&wb, sheet), [1, 4]);
    assert_eq!(wb.sheet(sheet).unwrap().row_height(2), 0.0);
    // 合计 at least 2000 as well: only 苹果 and 葡萄 still.
    wb.edit(Origin::User, |tx| {
        tx.filter_column(
            sheet,
            3,
            Some(ColumnFilter::Custom {
                first: Condition {
                    op: FilterOp::GreaterOrEqual,
                    value: "2600".into(),
                },
                second: None,
                and: true,
            }),
        )
    })
    .unwrap();
    assert_eq!(shown_rows(&wb, sheet), [4]);
    // A change shows nothing new until 重新应用, as in Excel.
    wb.edit(Origin::User, |tx| tx.set_input(sheet, at("B2"), "1500"))
        .unwrap();
    assert_eq!(shown_rows(&wb, sheet), [4]);
    wb.edit(Origin::User, |tx| tx.reapply_filter(sheet))
        .unwrap();
    assert_eq!(shown_rows(&wb, sheet), [1, 4]);
    // A row typed right below the range joins it when applied again.
    wb.edit(Origin::User, |tx| {
        tx.set_input(sheet, at("A6"), "苹果")?;
        tx.set_input(sheet, at("D6"), "9000")?;
        tx.reapply_filter(sheet)
    })
    .unwrap();
    let filter = wb.sheet(sheet).unwrap().props().filter.clone().unwrap();
    assert_eq!(filter.range, range("A1:D6"));
    assert!(!filter.hidden.contains(&5));
    // 清除 shows every row; turning the filter off drops it.
    wb.edit(Origin::User, |tx| tx.clear_filter(sheet)).unwrap();
    assert_eq!(shown_rows(&wb, sheet), [1, 2, 3, 4]);
    wb.edit(Origin::User, |tx| tx.set_auto_filter(sheet, None))
        .unwrap();
    assert!(wb.sheet(sheet).unwrap().props().filter.is_none());
}

#[test]
fn the_filter_moves_with_rows_and_columns_and_sorting_keeps_it() {
    let (mut wb, sheet) = fruit();
    wb.edit(Origin::User, |tx| {
        tx.set_auto_filter(sheet, Some(range("A1:D5")))?;
        tx.filter_column(
            sheet,
            1,
            Some(ColumnFilter::Custom {
                first: Condition {
                    op: FilterOp::Less,
                    value: "1000".into(),
                },
                second: None,
                and: true,
            }),
        )
    })
    .unwrap();
    assert_eq!(shown_rows(&wb, sheet), [2, 3]);
    // Sorting by 一月 the other way: the hidden rows follow their values.
    wb.edit(Origin::User, |tx| {
        tx.sort(sheet, range("A1:D5"), &by(1, false))
    })
    .unwrap();
    assert_eq!(
        column(&wb, sheet, "A"),
        ["产品", "橙子", "香蕉", "苹果", "葡萄"]
    );
    assert_eq!(shown_rows(&wb, sheet), [1, 2]);
    // A row in at the top and a column in at the left move it all.
    wb.edit(Origin::User, |tx| {
        tx.insert_rows(sheet, 0, 1)?;
        tx.insert_columns(sheet, 0, 1)
    })
    .unwrap();
    let filter = wb.sheet(sheet).unwrap().props().filter.clone().unwrap();
    assert_eq!(filter.range, range("B2:E6"));
    assert_eq!(filter.columns.keys().copied().collect::<Vec<_>>(), [2]);
    assert_eq!(
        filter.hidden.iter().copied().collect::<Vec<_>>(),
        [4, 5],
        "苹果 and 葡萄, a row down"
    );
    assert_eq!(wb.value(sheet, at("B5")), Value::Text("苹果".into()));
}
