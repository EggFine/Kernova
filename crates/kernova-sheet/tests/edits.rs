//! Undoable edits: reference adjustment, sheets, undo and redo, CSV and
//! Kernova's JSON.

use kernova_chart::ChartKind;
use kernova_sheet::csv::{export_csv, import_csv};
use kernova_sheet::{
    Anchor, CellError, CellRange, CellRef, CellStyle, DateUnit, EditError, History, Object,
    ObjectId, ObjectKind, Origin, PasteOptions, PasteWhat, Series, SeriesType, SheetId, Value,
    Workbook,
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
fn copying_a_sheet() {
    let (mut wb, first, second) = sample();
    let name = wb.sheet(first).unwrap().name().to_owned();
    edit_and_check(&mut wb, |tx| {
        tx.set_input(first, at("D8"), "=D9*2")?;
        tx.set_input(first, at("D9"), "4")?;
        tx.set_input(first, at("F8"), "=SEQUENCE(2)")?;
        tx.set_column_width(first, 3, Some(20.0))?;
        tx.set_sheet_hidden(first, true)
    });
    edit_and_check(&mut wb, |tx| tx.copy_sheet(first, Some(1)).map(|_| ()));
    let copy = wb.sheets()[1].id();
    assert!(copy != first && copy != second);
    let sheet = wb.sheet(copy).unwrap();
    assert_eq!(sheet.name(), format!("{name} (2)"));
    assert!(!sheet.hidden());
    assert_eq!(sheet.props().columns.get(&3), Some(&20.0));
    // It reads its own cells, and spills.
    edit_and_check(&mut wb, |tx| tx.set_input(copy, at("D9"), "5"));
    assert_eq!(wb.value(copy, at("D8")), Value::Number(10.0));
    assert_eq!(wb.value(first, at("D8")), Value::Number(8.0));
    assert_eq!(wb.value(copy, at("F9")), Value::Number(2.0));
    // A copy of the copy counts on.
    edit_and_check(&mut wb, |tx| tx.copy_sheet(copy, None).map(|_| ()));
    assert_eq!(wb.sheets().last().unwrap().name(), format!("{name} (3)"));
    // A long name is cut for the number to fit.
    let long = "表".repeat(31);
    edit_and_check(&mut wb, |tx| tx.rename_sheet(second, &long));
    edit_and_check(&mut wb, |tx| tx.copy_sheet(second, None).map(|_| ()));
    let cut = "表".repeat(27) + " (2)";
    assert_eq!(wb.sheets().last().unwrap().name(), cut);
}

#[test]
fn copying_a_sheet_with_a_chart() {
    let mut wb = Workbook::new();
    let first = wb.active();
    edit_and_check(&mut wb, |tx| {
        tx.set_input(first, at("A1"), "=SEQUENCE(4)")?;
        tx.set_input(first, at("B1"), "7")
    });
    // Its numbers are spilled ones, which no cell holds.
    let kind = ChartKind::ColumnClustered;
    let of = wb.chart_range(first, range("A1:A9"), kind).unwrap();
    assert_eq!(of.range, range("A1:A4"));
    let chart = wb.new_chart(&of, kind, 9.0).unwrap();
    let anchor = Anchor::Page {
        x: 0,
        y: 0,
        width: 100,
        height: 100,
    };
    let mut id = None;
    edit_and_check(&mut wb, |tx| {
        let chart = ObjectKind::Chart(Box::new(chart.clone()));
        id = Some(tx.add_object(first, Object::new("", anchor, chart))?);
        Ok(())
    });
    let id = id.unwrap();
    let shown = |wb: &Workbook, id: ObjectId| {
        let chart = wb.chart(id).unwrap();
        let numbers = &chart.groups[0].series[0].values.values;
        numbers.iter().flatten().copied().collect::<Vec<_>>()
    };
    assert_eq!(shown(&wb, id), [1.0, 2.0, 3.0, 4.0]);
    edit_and_check(&mut wb, |tx| tx.copy_sheet(first, None).map(|_| ()));
    let copy = wb.sheets()[1].id();
    let copied = wb.sheets()[1].objects()[0].clone();
    assert_ne!(copied.id, id);
    assert_eq!(copied.name, wb.object(id).unwrap().1.name);
    // Each shows the cells of its own sheet.
    edit_and_check(&mut wb, |tx| {
        tx.set_input(copy, at("A1"), "=SEQUENCE(4)*10")
    });
    assert_eq!(shown(&wb, copied.id), [10.0, 20.0, 30.0, 40.0]);
    assert_eq!(shown(&wb, id), [1.0, 2.0, 3.0, 4.0]);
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
fn cutting_and_pasting_moves_cells_and_the_references_to_them() {
    let (mut wb, first, second) = sample();
    edit_and_check(&mut wb, |tx| {
        tx.move_range(first, range("A2:A3"), first, at("D2"))
    });
    assert_eq!(wb.value(first, at("D2")), Value::Number(2.0));
    assert_eq!(wb.value(first, at("D3")), Value::Number(3.0));
    assert_eq!(wb.value(first, at("A2")), Value::Empty);
    // References to the moved cells follow them, on every sheet; one that
    // only partly covers them stays.
    assert_eq!(formula(&wb, first, "B2"), "D3*2");
    assert_eq!(formula(&wb, first, "B1"), "SUM(A1:A5)");
    assert_eq!(formula(&wb, second, "A1"), "Sheet1!D3+Sheet1!A1:A2");
    assert_eq!(formula(&wb, second, "A2"), "SUM(Sheet1!A2:A4)");
    // A moved formula still points where it did, now with its sheet.
    edit_and_check(&mut wb, |tx| {
        tx.move_range(first, range("B2"), second, at("C1"))
    });
    assert_eq!(formula(&wb, second, "C1"), "Sheet1!D3*2");
    assert_eq!(wb.value(second, at("C1")), Value::Number(6.0));
    // References to cells written over are broken.
    edit_and_check(&mut wb, |tx| {
        tx.move_range(first, range("A4"), first, at("A5"))
    });
    assert_eq!(formula(&wb, first, "B3"), "#REF!+A:A");
    assert_eq!(wb.value(first, at("A5")), Value::Number(4.0));
    // Part of a merged cell does not move.
    wb.edit(Origin::User, |tx| tx.merge(first, range("F1:G1")))
        .unwrap();
    let error = wb
        .edit(Origin::User, |tx| {
            tx.move_range(first, range("F1"), first, at("F5"))
        })
        .unwrap_err();
    assert!(matches!(error, EditError::Invalid(_)));
}

#[test]
fn the_fill_handle_carries_on_series_and_copies_the_rest() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        tx.set_input(sheet, at("A1"), "1")?;
        tx.set_input(sheet, at("A2"), "2")?;
        tx.set_input(sheet, at("B1"), "第1周")?;
        tx.set_input(sheet, at("C1"), "十一月")?;
        tx.set_input(sheet, at("D1"), "=A1*2")?;
        tx.set_input(sheet, at("E1"), "产品")?;
        tx.set_input(sheet, at("F5"), "2026/1/31")?;
        tx.set_input(sheet, at("G5"), "7")
    })
    .unwrap();
    edit_and_check(&mut wb, |tx| {
        tx.auto_fill(sheet, range("A1:E2"), range("A1:E4"))
    });
    let text = |wb: &Workbook, place: &str| match wb.value(sheet, at(place)) {
        Value::Text(text) => text,
        other => panic!("{place}: {other:?}"),
    };
    assert_eq!(wb.value(sheet, at("A4")), Value::Number(4.0));
    // One cell and an empty one repeat as a pair.
    assert_eq!(text(&wb, "B3"), "第1周");
    assert_eq!(wb.value(sheet, at("B4")), Value::Empty);
    edit_and_check(&mut wb, |tx| {
        tx.auto_fill(sheet, range("B1"), range("B1:B3"))
    });
    assert_eq!(text(&wb, "B3"), "第3周");
    edit_and_check(&mut wb, |tx| {
        tx.auto_fill(sheet, range("C1"), range("C1:C3"))
    });
    assert_eq!(text(&wb, "C2"), "十二月");
    assert_eq!(text(&wb, "C3"), "一月");
    assert_eq!(formula(&wb, sheet, "D3"), "A3*2");
    assert_eq!(text(&wb, "E3"), "产品");
    // A date steps by a day, up as well as down, and keeps its format.
    edit_and_check(&mut wb, |tx| {
        tx.auto_fill(sheet, range("F5"), range("F5:F6"))
    });
    edit_and_check(&mut wb, |tx| {
        tx.auto_fill(sheet, range("F5"), range("F3:F5"))
    });
    assert_eq!(wb.display(sheet, at("F6")), "2026/2/1");
    assert_eq!(wb.display(sheet, at("F3")), "2026/1/29");
    // One number is copied, as Excel's fill handle does.
    edit_and_check(&mut wb, |tx| {
        tx.auto_fill(sheet, range("G5"), range("G5:I5"))
    });
    assert_eq!(wb.value(sheet, at("I5")), Value::Number(7.0));
    let error = wb
        .edit(Origin::User, |tx| {
            tx.auto_fill(sheet, range("A1"), range("B2:B3"))
        })
        .unwrap_err();
    assert!(matches!(error, EditError::Invalid(_)));
}

#[test]
fn series_step_from_the_first_cell_and_stop() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        tx.set_input(sheet, at("A1"), "1")?;
        tx.set_input(sheet, at("B1"), "2")?;
        tx.set_input(sheet, at("C1"), "2026/1/31")?;
        tx.set_input(sheet, at("D1"), "星期一")
    })
    .unwrap();
    let linear = Series {
        rows: false,
        kind: SeriesType::Linear,
        step: 2.0,
        stop: Some(8.0),
    };
    edit_and_check(&mut wb, |tx| tx.fill_series(sheet, range("A1:A6"), linear));
    let numbers: Vec<Value> = (1..=6)
        .map(|row| wb.value(sheet, at(&format!("A{row}"))))
        .collect();
    assert_eq!(
        numbers,
        [
            Value::Number(1.0),
            Value::Number(3.0),
            Value::Number(5.0),
            Value::Number(7.0),
            Value::Empty,
            Value::Empty
        ]
    );
    let growth = Series {
        rows: true,
        kind: SeriesType::Growth,
        step: 3.0,
        stop: None,
    };
    edit_and_check(&mut wb, |tx| tx.fill_series(sheet, range("B1:B1"), growth));
    let months = Series {
        rows: false,
        kind: SeriesType::Date(DateUnit::Month),
        step: 1.0,
        stop: None,
    };
    edit_and_check(&mut wb, |tx| tx.fill_series(sheet, range("C1:C3"), months));
    assert_eq!(wb.display(sheet, at("C2")), "2026/2/28");
    assert_eq!(wb.display(sheet, at("C3")), "2026/3/31");
    let auto = Series {
        kind: SeriesType::AutoFill,
        ..months
    };
    edit_and_check(&mut wb, |tx| tx.fill_series(sheet, range("D1:D3"), auto));
    assert_eq!(wb.value(sheet, at("D3")), Value::Text("星期三".into()));
    let across = Series {
        rows: true,
        ..growth
    };
    wb.edit(Origin::User, |tx| {
        tx.fill_series(sheet, range("B5:E5"), across)
    })
    .unwrap();
    edit_and_check(&mut wb, |tx| {
        tx.set_input(sheet, at("B5"), "2")?;
        tx.fill_series(sheet, range("B5:E5"), across)
    });
    assert_eq!(wb.value(sheet, at("E5")), Value::Number(54.0));
}

#[test]
fn a_copy_survives_undo_reused_ids_and_inserting_rows_on_its_source() {
    use kernova_sheet::{Corner, ImageData, ImageFormat, Picture};
    let mut wb = Workbook::new();
    let src = wb.active();
    let (dst, _) = wb
        .edit(Origin::User, |tx| tx.add_sheet(None, None))
        .unwrap();
    let image = |byte| ImageData {
        format: ImageFormat::Png,
        bytes: vec![byte; 9].into(),
        width: 1,
        height: 1,
        figure: None,
        editing: None,
    };
    let (_, add) = wb
        .edit(Origin::User, |tx| {
            tx.set_input(src, at("A1"), "3")?;
            tx.set_input(src, at("B1"), "=A1*2")?;
            tx.set_style(
                src,
                range("A1"),
                CellStyle {
                    bold: true,
                    ..Default::default()
                },
            )?;
            let id = tx.add_image(image(1))?;
            let anchor = Anchor::Cell {
                from: Corner::default(),
                width: 30000,
                height: 30000,
            };
            tx.add_object(
                src,
                Object::new(
                    "image",
                    anchor,
                    ObjectKind::Picture(Box::new(Picture::from(id))),
                ),
            )
        })
        .unwrap();
    let snapshot = wb.copy_cells(src, range("A1:B2")).unwrap();
    let mut history = History::default();
    history.record(add);
    history.undo(&mut wb).unwrap();
    wb.edit(Origin::User, |tx| {
        tx.add_image(image(2))?;
        tx.set_input(src, at("A1"), "42")?;
        tx.set_style(
            src,
            range("A1"),
            CellStyle {
                italic: true,
                ..Default::default()
            },
        )?;
        tx.insert_rows(src, 0, 1)
    })
    .unwrap();
    edit_and_check(&mut wb, |tx| {
        tx.paste_cells(&snapshot, dst, range("D3"), PasteOptions::default())
            .map(drop)
    });
    assert_eq!(wb.value(src, at("A2")), Value::Number(42.));
    assert!(wb.cell_style(src, at("A2")).italic);
    assert!(wb.cell_style(dst, at("D3")).bold);
    assert_eq!(formula(&wb, dst, "E3"), "D3*2");
    assert_eq!(wb.value(dst, at("E3")), Value::Number(6.));
    let picture = wb.sheet(dst).unwrap().objects()[0].images()[0];
    assert_eq!(wb.image(picture), Some(&image(1)));
}

#[test]
fn paste_special_puts_down_what_is_asked() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    let bold = CellStyle {
        bold: true,
        ..CellStyle::default()
    };
    wb.edit(Origin::User, |tx| {
        tx.set_input(sheet, at("A1"), "1")?;
        tx.set_input(sheet, at("A2"), "2")?;
        tx.set_input(sheet, at("B1"), "=A1*10")?;
        tx.set_input(sheet, at("B2"), "=A2*10")?;
        tx.set_style(sheet, range("A1:B2"), bold.clone())?;
        tx.set_input(sheet, at("H1"), "x")?;
        tx.set_input(sheet, at("M1"), "合并")?;
        tx.merge(sheet, range("M1:N1"))?;
        tx.set_column_width(sheet, 1, Some(20.0))
    })
    .unwrap();
    let is_bold = |wb: &Workbook, place: &str| wb.cell_style(sheet, at(place)).bold;
    let paste = |what| PasteOptions {
        what,
        ..PasteOptions::default()
    };
    edit_and_check(&mut wb, |tx| {
        let pasted = tx.paste(
            sheet,
            range("A1:B2"),
            sheet,
            range("D3"),
            paste(PasteWhat::All),
        )?;
        assert_eq!(pasted, range("D3:E4"));
        Ok(())
    });
    assert_eq!(formula(&wb, sheet, "E4"), "D4*10");
    assert!(is_bold(&wb, "D3"));
    edit_and_check(&mut wb, |tx| {
        tx.paste(
            sheet,
            range("B1:B2"),
            sheet,
            range("G1"),
            paste(PasteWhat::Values),
        )
        .map(drop)
    });
    assert_eq!(wb.value(sheet, at("G2")), Value::Number(20.0));
    assert_eq!(formula(&wb, sheet, "G2"), "");
    assert!(!is_bold(&wb, "G2"));
    edit_and_check(&mut wb, |tx| {
        tx.paste(
            sheet,
            range("A1"),
            sheet,
            range("H1"),
            paste(PasteWhat::Formats),
        )
        .map(drop)
    });
    assert_eq!(wb.value(sheet, at("H1")), Value::Text("x".into()));
    assert!(is_bold(&wb, "H1"));
    // One cell copied over three is repeated.
    edit_and_check(&mut wb, |tx| {
        tx.paste(
            sheet,
            range("B1"),
            sheet,
            range("I1:I3"),
            paste(PasteWhat::Formulas),
        )
        .map(drop)
    });
    assert_eq!(formula(&wb, sheet, "I3"), "H3*10");
    assert!(!is_bold(&wb, "I3"));
    // Rows and columns swap, a reference to the left now pointing up.
    edit_and_check(&mut wb, |tx| {
        let options = PasteOptions {
            transpose: true,
            ..PasteOptions::default()
        };
        let pasted = tx.paste(sheet, range("A1:B1"), sheet, range("K1"), options)?;
        assert_eq!(pasted, range("K1:K2"));
        Ok(())
    });
    assert_eq!(formula(&wb, sheet, "K2"), "K1*10");
    assert_eq!(wb.value(sheet, at("K2")), Value::Number(10.0));
    // Empty cells copied leave what is there.
    edit_and_check(&mut wb, |tx| {
        let options = PasteOptions {
            skip_blanks: true,
            ..PasteOptions::default()
        };
        tx.paste(sheet, range("G3:H3"), sheet, range("H1"), options)
            .map(drop)
    });
    assert_eq!(wb.value(sheet, at("H1")), Value::Text("x".into()));
    edit_and_check(&mut wb, |tx| {
        tx.paste(
            sheet,
            range("M1:N1"),
            sheet,
            range("M5"),
            paste(PasteWhat::All),
        )
        .map(drop)
    });
    assert!(
        wb.sheet(sheet)
            .unwrap()
            .props()
            .merges
            .contains(&range("M5:N5"))
    );
    edit_and_check(&mut wb, |tx| {
        tx.paste(
            sheet,
            range("B1"),
            sheet,
            range("P1"),
            paste(PasteWhat::ColumnWidths),
        )
        .map(drop)
    });
    assert_eq!(
        wb.sheet(sheet).unwrap().props().columns.get(&15),
        Some(&20.0)
    );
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
