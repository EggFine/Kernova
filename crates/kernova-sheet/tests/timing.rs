//! How long recalculation takes. Run with
//! `cargo test --release -p kernova-sheet --test timing -- --ignored --nocapture --test-threads 1`.

use kernova_sheet::{CellRange, CellRef, Origin, SheetId, Workbook};
use std::time::Instant;

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn filled(columns: &[(&str, &str)], rows: u32) -> (Workbook, SheetId) {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        for (first, text) in columns {
            let first = at(first);
            tx.set_input(sheet, first, text)?;
            tx.fill(
                sheet,
                CellRange::cell(first),
                CellRange::new(first, CellRef::new(rows - 1, first.col)),
            )?;
        }
        Ok(())
    })
    .unwrap();
    (wb, sheet)
}

/// The best of a few runs of typing something in A1, in milliseconds.
fn typing(wb: &mut Workbook, sheet: SheetId, cell: &str) -> f64 {
    (0..7)
        .map(|i| {
            let start = Instant::now();
            wb.edit(Origin::User, |tx| {
                tx.set_input(sheet, at(cell), &(i + 2).to_string())
            })
            .unwrap();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .fold(f64::INFINITY, f64::min)
}

fn everything(wb: &mut Workbook) -> f64 {
    let start = Instant::now();
    wb.recalculate();
    start.elapsed().as_secs_f64() * 1000.0
}

fn time(what: &str, columns: &[(&str, &str)], rows: u32, cell: &str) -> f64 {
    let start = Instant::now();
    let (mut wb, sheet) = filled(columns, rows);
    let made = start.elapsed().as_secs_f64() * 1000.0;
    let one = typing(&mut wb, sheet, cell);
    let all = everything(&mut wb);
    println!("{what}: made {made:.0} ms, one edit {one:.2} ms, everything {all:.1} ms");
    one
}

#[test]
#[ignore = "only tells the time in a release build"]
fn a_chain_of_a_hundred_thousand_formulas() {
    let took = time(
        "100 000 formulas each from the one above",
        &[("A1", "1"), ("A2", "=A1+1")],
        100_000,
        "A1",
    );
    assert!(took < 100.0, "{took} ms");
}

#[test]
#[ignore = "only tells the time in a release build"]
fn other_shapes() {
    time(
        "100 000 rows of =A1*2 and a total",
        &[("A1", "5"), ("B1", "=A1*2"), ("D1", "=SUM($B$1:$B$100000)")],
        1,
        "A1",
    );
    let rows = [("A1", "5"), ("B1", "=A1*2"), ("C1", "=B1+A1")];
    time("100 000 rows of =A1*2, =B1+A1", &rows, 100_000, "A500");
    let rows = [("A1", "5"), ("B1", "=SUM(A$1:A1)")];
    time("20 000 running totals, first changed", &rows, 20_000, "A1");
    time(
        "20 000 running totals, last changed",
        &rows,
        20_000,
        "A20000",
    );
    let rows = [
        ("A1", "=ROW()"),
        ("B1", "7"),
        ("C1", "=VLOOKUP(ROW(),A$1:B$20000,2,FALSE)"),
    ];
    time("20 000 exact lookups in 20 000 rows", &rows, 20_000, "B7");
    let rows = [("A1", "5"), ("B1", "=COUNTIF(A$1:A$5000,A1)")];
    time("5 000 COUNTIFs over 5 000 rows", &rows, 5_000, "A7");
}
