//! How long recalculation takes. Run with
//! `cargo test --release -p kernova-sheet --test timing -- --ignored --nocapture --test-threads 1`.

use kernova_sheet::{CellRange, CellRef, Origin, SheetId, SortKey, SortOptions, Workbook};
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
    (0..if cfg!(debug_assertions) { 1 } else { 3 })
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

/// Runs one shape after another; `ONLY` picks those with it in their name.
#[test]
#[ignore = "only tells the time in a release build"]
fn other_shapes() {
    type Shape = (
        &'static str,
        &'static [(&'static str, &'static str)],
        u32,
        &'static str,
    );
    let shapes: &[Shape] = &[
        (
            "100 000 rows of =A1*2, =B1+A1",
            &[("A1", "5"), ("B1", "=A1*2"), ("C1", "=B1+A1")],
            100_000,
            "A500",
        ),
        (
            "20 000 running totals, first changed",
            &[("A1", "5"), ("B1", "=SUM(A$1:A1)")],
            20_000,
            "A1",
        ),
        (
            "20 000 running totals, last changed",
            &[("A1", "5"), ("B1", "=SUM(A$1:A1)")],
            20_000,
            "A20000",
        ),
        (
            "20 000 exact VLOOKUPs in 20 000 rows",
            &[
                ("A1", "=ROW()"),
                ("B1", "7"),
                ("C1", "=VLOOKUP(ROW(),A$1:B$20000,2,FALSE)"),
            ],
            20_000,
            "B7",
        ),
        (
            "20 000 INDEX and MATCH in 20 000 rows",
            &[
                ("A1", "=ROW()"),
                ("B1", "7"),
                ("C1", "=INDEX(B$1:B$20000,MATCH(ROW(),A$1:A$20000,0))"),
            ],
            20_000,
            "B7",
        ),
        (
            "20 whole columns against a row of three",
            &[
                ("A1", "5"),
                ("B1", "7"),
                ("C1", "=SUMPRODUCT((A:A={5,6,7})*B:B)"),
                ("D1", "=COUNT(HLOOKUP(A:A,A$1:B$3,{1,2,3},FALSE))"),
            ],
            20,
            "A7",
        ),
        (
            "10 000 COUNTIFs over 10 000 rows",
            &[("A1", "5"), ("B1", "=COUNTIF(A$1:A$10000,A1)")],
            10_000,
            "A7",
        ),
        (
            "10 000 SUMIFS over 10 000 rows",
            &[
                ("A1", "5"),
                ("B1", "7"),
                (
                    "C1",
                    "=SUMIFS(B$1:B$10000,A$1:A$10000,A1,B$1:B$10000,\">3\")",
                ),
            ],
            10_000,
            "B7",
        ),
        (
            "100 000 COUNTIFs of other values each",
            &[
                ("A1", "=MOD(ROW()*7919,10007)"),
                ("B1", "=COUNTIF(A$1:A$100000,A1)"),
            ],
            100_000,
            "D1",
        ),
        (
            "100 000 SUMIFS of other values each",
            &[
                ("A1", "=MOD(ROW()*7919,10007)"),
                ("B1", "=ROW()"),
                (
                    "C1",
                    "=SUMIFS(B$1:B$100000,A$1:A$100000,A1,B$1:B$100000,\">50\")",
                ),
            ],
            100_000,
            "D1",
        ),
        (
            "100 000 COUNTIFs of more than each",
            &[
                ("A1", "=MOD(ROW()*7919,10007)"),
                ("B1", "=COUNTIF(A$1:A$100000,\">\"&A1)"),
            ],
            100_000,
            "D1",
        ),
        (
            "2 000 SUMPRODUCTs over 2 000 rows",
            &[
                ("A1", "5"),
                ("B1", "7"),
                ("C1", "=SUMPRODUCT((A$1:A$2000=A1)*B$1:B$2000)"),
            ],
            2_000,
            "B7",
        ),
        (
            "10 000 RANKs over 10 000 rows",
            &[
                ("A1", "=MOD(ROW()*7919,10007)"),
                ("B1", "=RANK(A1,A$1:A$10000)"),
            ],
            10_000,
            "D1",
        ),
    ];
    let only = std::env::var("ONLY").unwrap_or_default();
    for (what, columns, rows, cell) in shapes {
        if what.contains(&only) {
            time(what, columns, *rows, cell);
        }
    }
}

#[test]
#[ignore = "takes a while; for reading, with --nocapture"]
fn rows_put_into_a_million_cells() {
    let (mut wb, sheet) = filled(
        &[
            ("A1", "7"),
            ("B1", "=A1*2"),
            ("C1", "3"),
            ("D1", "4"),
            ("E1", "5"),
            ("F1", "6"),
            ("G1", "x"),
            ("H1", "8"),
            ("I1", "9"),
            ("J1", "10"),
        ],
        100_000,
    );
    let timed = |wb: &mut Workbook, what: &str, row: u32, put: bool| {
        let start = Instant::now();
        wb.edit(Origin::User, |tx| match put {
            true => tx.insert_rows(sheet, row, 1),
            false => tx.delete_rows(sheet, row, 1),
        })
        .unwrap();
        println!("{what}: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
    };
    for row in [50_000, 10, 99_990] {
        timed(&mut wb, &format!("a row in at {row}"), row, true);
        timed(&mut wb, &format!("a row out at {row}"), row, false);
    }
    let start = Instant::now();
    let used = wb.used_range(sheet);
    println!(
        "used range {used:?}: {:.2} ms",
        start.elapsed().as_secs_f64() * 1000.0
    );
    println!("everything: {:.1} ms", everything(&mut wb));
}

#[test]
#[ignore = "takes a while; for reading, with --nocapture"]
fn a_million_cells_sorted() {
    let mut wb = Workbook::new();
    let sheet = wb.active();
    let words = ["北京", "上海", "广州", "深圳", "成都", "杭州", "武汉"];
    wb.edit(Origin::User, |tx| {
        for row in 0..100_000u32 {
            let mixed = row.wrapping_mul(2_654_435_761) >> 7;
            for col in 0..10u32 {
                let text = match col {
                    0 => words[(mixed % 7) as usize].to_owned(),
                    1 => format!("客户 {}", mixed % 5000),
                    2 => format!("=D{0}*E{0}", row + 1),
                    _ => (mixed % (100 * col)).to_string(),
                };
                tx.set_input(sheet, CellRef::new(row, col), &text)?;
            }
        }
        Ok(())
    })
    .unwrap();
    let range: CellRange = "A1:J100000".parse().unwrap();
    for (what, line, descending) in [("numbers", 4, false), ("text", 1, true)] {
        let options = SortOptions {
            keys: vec![SortKey { line, descending }],
            ..SortOptions::default()
        };
        let start = Instant::now();
        let edit = wb.edit(Origin::User, |tx| tx.sort(sheet, range, &options));
        let sorted = start.elapsed().as_secs_f64() * 1000.0;
        let start = Instant::now();
        wb.apply(&edit.unwrap().1.inverted()).unwrap();
        let back = start.elapsed().as_secs_f64() * 1000.0;
        println!("sorted by {what}: {sorted:.1} ms, back {back:.1} ms");
    }
    println!("everything: {:.1} ms", everything(&mut wb));
}

#[test]
#[ignore = "allocates a million rows; run on a development machine with --ignored --nocapture"]
fn a_million_rows_with_structured_references() {
    use kernova_sheet::{Cell, SheetProps, Value};
    let start = Instant::now();
    let mut builder = Workbook::builder();
    let rows = (0..=1_000_000).map(|row| {
        (
            CellRef::new(row, 0),
            Cell::value(if row == 0 {
                Value::Text("金额".into())
            } else {
                Value::Number(1.)
            }),
        )
    });
    builder.sheet(
        SheetProps {
            name: "销售".into(),
            ..Default::default()
        },
        rows,
    );
    let mut book = builder.build();
    let sheet = book.active();
    let loaded = start.elapsed();
    book.edit(Origin::User, |tx| {
        tx.create_table(sheet, "A1:A1000001".parse().unwrap(), "订单")?;
        tx.set_formula(sheet, at("B1"), "SUM(订单[金额])")
    })
    .unwrap();
    assert_eq!(book.value(sheet, at("B1")), Value::Number(1_000_000.));
    let calculated = start.elapsed();
    book.edit(Origin::User, |tx| tx.set_input(sheet, at("A1000001"), "3"))
        .unwrap();
    assert_eq!(book.value(sheet, at("B1")), Value::Number(1_000_002.));
    eprintln!(
        "1M rows, load {loaded:?}, SUM {:?}, change last row {:?}",
        calculated - loaded,
        start.elapsed() - calculated
    );
}
