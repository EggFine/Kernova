//! What becomes of an edit when others come before it: people who change a
//! workbook at the same time, and an earlier change taken back under later
//! ones.

use kernova_sheet::*;
use std::mem::size_of_val;

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn range(text: &str) -> CellRange {
    text.parse().unwrap()
}

fn book(cells: &[(&str, &str)]) -> (Workbook, SheetId) {
    let mut book = Workbook::new();
    let sheet = book.active();
    edit(&mut book, |tx| {
        cells
            .iter()
            .try_for_each(|(cell, text)| tx.set_input(sheet, at(cell), text))
    });
    (book, sheet)
}

fn edit(book: &mut Workbook, f: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>) -> Transaction {
    book.edit(Origin::User, f).unwrap().1
}

fn input(book: &Workbook, sheet: SheetId, cell: &str) -> String {
    let cell = book.sheet(sheet).unwrap().cell(at(cell));
    cell.map_or(String::new(), |cell| match cell.formula_text() {
        Some(text) => format!("={text}"),
        None => cell.computed().display(),
    })
}

fn all(book: &Workbook, sheet: SheetId, cells: &[&str]) -> Vec<String> {
    cells.iter().map(|cell| input(book, sheet, cell)).collect()
}

/// Two people edit the same workbook at once; what both see in the end.
fn together(
    start: &Workbook,
    a: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
    b: impl FnOnce(&mut Tx<'_>) -> Result<(), EditError>,
) -> Workbook {
    let (mut one, mut two) = (start.clone(), start.clone());
    let a = edit(&mut one, a);
    let b = edit(&mut two, b);
    let priority = Priority {
        left: Side::A,
        wins: Side::A,
    };
    let (a, b) = a.meet(&b, priority);
    one.apply(&b).unwrap();
    two.apply(&a).unwrap();
    assert!(one == two);
    one
}

#[test]
fn references_follow_a_cut_and_not_a_sort() {
    let (start, sheet) = book(&[
        ("A1", "3"),
        ("A2", "1"),
        ("A3", "2"),
        ("D1", "=A1"),
        ("D2", "=SUM(A1:A3)"),
    ]);
    let cut = |tx: &mut Tx<'_>| tx.move_range(sheet, range("A1:A3"), sheet, at("B5"));
    let sort = |tx: &mut Tx<'_>| {
        let key = SortKey {
            line: 0,
            descending: false,
        };
        let options = SortOptions {
            keys: vec![key],
            ..SortOptions::default()
        };
        tx.sort(sheet, range("A1:A3"), &options)
    };
    // Someone else is just writing =A1*2.
    let write = |tx: &mut Tx<'_>| tx.set_input(sheet, at("E1"), "=A1*2+SUM(A1:A3)");
    let after = together(&start, cut, write);
    assert_eq!(
        all(&after, sheet, &["D1", "D2", "E1"]),
        ["=B5", "=SUM(B5:B7)", "=B5*2+SUM(B5:B7)"]
    );
    let after = together(&start, sort, write);
    assert_eq!(
        all(&after, sheet, &["A1", "A2", "A3", "D1", "D2", "E1"]),
        ["1", "2", "3", "=A1", "=SUM(A1:A3)", "=A1*2+SUM(A1:A3)"]
    );
}

#[test]
fn what_is_set_in_a_line_goes_with_it_when_it_is_sorted() {
    let (start, sheet) = book(&[
        ("A1", "3"),
        ("B1", "三"),
        ("C1", "=A1*2"),
        ("A2", "1"),
        ("B2", "一"),
        ("A3", "2"),
        ("B3", "二"),
    ]);
    let sort = |tx: &mut Tx<'_>| {
        let key = SortKey {
            line: 0,
            descending: false,
        };
        let options = SortOptions {
            keys: vec![key],
            ..SortOptions::default()
        };
        tx.sort(sheet, range("A1:D3"), &options)
    };
    let after = together(&start, sort, |tx| {
        tx.set_input(sheet, at("B1"), "叁")?;
        tx.set_input(sheet, at("C1"), "=A1*3+$A$2")?;
        tx.set_input(sheet, at("D2"), "=B2&A1")
    });
    // The line of 3 is the last now, and that of 1 the first.
    assert_eq!(
        all(&after, sheet, &["A3", "B3", "C3"]),
        ["3", "叁", "=A3*3+$A$2"]
    );
    assert_eq!(
        all(&after, sheet, &["A1", "B1", "D1"]),
        ["1", "一", "=B1&#REF!"]
    );
    assert_eq!(input(&after, sheet, "C1"), "");
}

#[test]
fn rows_put_in_and_taken_out_carry_everything_along() {
    let (mut start, sheet) = book(&[("A5", "5"), ("A9", "9")]);
    edit(&mut start, |tx| {
        tx.merge(sheet, range("B4:C6"))?;
        tx.define_name("区域", Some("$A$5:$A$9"), sheet)
    });
    let write = |tx: &mut Tx<'_>| {
        tx.set_input(sheet, at("D1"), "=SUM(A5:A9)+SUM(A:A)+A4")?;
        tx.set_input(sheet, at("A6"), "6")?;
        tx.merge(sheet, range("E8:E9"))?;
        tx.define_name("新", Some("$A$6"), sheet)?;
        tx.set_row_height(sheet, 7, Some(40.0))
    };
    // Rows at the first row of the range move it, rows inside it grow it.
    let after = together(&start, |tx| tx.insert_rows(sheet, 4, 2), write);
    assert_eq!(input(&after, sheet, "D1"), "=SUM(A7:A11)+SUM(A:A)+A4");
    let after = together(&start, |tx| tx.insert_rows(sheet, 5, 2), write);
    assert_eq!(input(&after, sheet, "D1"), "=SUM(A5:A11)+SUM(A:A)+A4");
    assert_eq!(input(&after, sheet, "A8"), "6");
    let props = after.sheet(sheet).unwrap().props();
    assert_eq!(props.merges, [range("B4:C8"), range("E10:E11")]);
    assert_eq!(props.rows.iter().next(), Some((&9, &40.0)));
    let names: Vec<_> = after.names().map(|name| name.refers_to.as_str()).collect();
    assert_eq!(names, ["Sheet1!$A$5:$A$11", "Sheet1!$A$8"]);

    // Rows 6 to 8 go, and what was just set in them.
    let after = together(&start, |tx| tx.delete_rows(sheet, 5, 3), write);
    assert_eq!(input(&after, sheet, "D1"), "=SUM(A5:A6)+SUM(A:A)+A4");
    assert_eq!(all(&after, sheet, &["A5", "A6"]), ["5", "9"]);
    let props = after.sheet(sheet).unwrap().props();
    assert_eq!(props.merges, [range("B4:C5")]);
    assert!(props.rows.is_empty());
    let names: Vec<_> = after.names().map(|name| name.refers_to.as_str()).collect();
    assert_eq!(names, ["Sheet1!$A$5:$A$6", "#REF!"]);
}

#[test]
fn content_and_format_of_a_cell_are_two_things() {
    let (start, sheet) = book(&[("A1", "1")]);
    let after = together(
        &start,
        |tx| tx.update_style(sheet, range("A1:B1"), |style| style.bold = true),
        |tx| {
            tx.set_input(sheet, at("A1"), "2")?;
            tx.update_style(sheet, range("B1:B1"), |style| style.italic = true)
        },
    );
    assert_eq!(input(&after, sheet, "A1"), "2");
    assert!(after.cell_style(sheet, at("A1")).bold);
    assert!(after.cell_style(sheet, at("B1")).bold);
}

#[test]
fn taking_back_deleted_rows_keeps_what_was_done_since() {
    let (mut book, sheet) = book(&[
        ("A5", "5"),
        ("A6", "六"),
        ("B1", "=A5"),
        ("B2", "=A5*2"),
        ("B3", "=SUM(A5:A9)"),
        ("A8", "8"),
    ]);
    let before = book.clone();
    let mut history = History::default();
    let request = RequestId::new();
    let deleted = edit(&mut book, |tx| tx.delete_rows(sheet, 4, 2));
    history.record_for(request, deleted);
    assert_eq!(
        all(&book, sheet, &["B1", "B2", "B3"]),
        ["=#REF!", "=#REF!*2", "=SUM(A5:A7)"]
    );
    // Since then: one of the two formulas written anew, a value below, a
    // row put in above, and a row's end somewhere else.
    for step in 0..3 {
        let later = edit(&mut book, |tx| match step {
            0 => tx.set_input(sheet, at("B2"), "=A6+1"),
            1 => tx.set_input(sheet, at("C6"), "后来"),
            _ => tx.insert_rows(sheet, 0, 1),
        });
        history.record(later);
    }
    assert_eq!(history.request_state(request), RequestState::Ready);
    history.take_back(request, &mut book).unwrap().unwrap();
    assert_eq!(
        all(&book, sheet, &["A6", "A7", "A9", "B2", "B3", "B4", "C9"]),
        ["5", "六", "8", "=A6", "=A9+1", "=SUM(A6:A10)", "后来"]
    );
    // And taking that back is one step, as are the others.
    while history.undo(&mut book).unwrap().is_some() {}
    assert!(book == before);
}

#[test]
fn a_request_someone_built_on_stays() {
    let (mut book, sheet) = book(&[("A1", "1"), ("A2", "2")]);
    let mut history = History::default();
    let request = RequestId::new();
    history.record_for(request, edit(&mut book, |tx| tx.insert_rows(sheet, 1, 1)));
    assert_eq!(history.request_state(request), RequestState::Ready);
    history.record(edit(&mut book, |tx| {
        tx.set_input(sheet, at("A2"), "写在新行里")
    }));
    assert_eq!(history.request_state(request), RequestState::Covered);
}

#[test]
fn a_row_in_a_big_sheet_takes_a_few_bytes_to_undo() {
    let mut builder = Workbook::builder();
    let cells = (0..200_000u32).map(|n| {
        (
            CellRef::new(n / 10, n % 10),
            Cell::value(Value::Number(n.into())),
        )
    });
    builder.sheet(SheetProps::default(), cells);
    let mut book = builder.build();
    let sheet = book.active();
    for rows in [true, false] {
        let made = edit(&mut book, |tx| match rows {
            true => tx.insert_rows(sheet, 3, 1),
            false => tx.insert_columns(sheet, 3, 1),
        });
        let [Step::Rearrange(step)] = made.steps.as_slice() else {
            panic!("{} steps", made.steps.len());
        };
        let size = size_of_val(&made) + size_of_val(&made.steps[0]) + size_of_val(&**step);
        assert!(size + step.from.len() + step.to.len() < 1024);
        assert!(step.reworded.is_empty());
        book.apply(&made.inverted()).unwrap();
    }
}
