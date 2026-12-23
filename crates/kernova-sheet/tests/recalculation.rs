//! Recalculating only what depends on an edit gives what recalculating
//! everything gives, whatever the edits.

use kernova_sheet::{
    Calculation, CellError, CellRange, CellRef, ColumnFilter, Condition, FilterOp, History, Origin,
    SheetId, SortKey, SortOptions, Value, Workbook,
};
use std::collections::BTreeMap;

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

/// Numbers that look random and are the same every time.
struct Random(u64);

impl Random {
    fn below(&mut self, most: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % u64::from(most)) as u32
    }

    fn one<'a, T: ?Sized>(&mut self, of: &[&'a T]) -> &'a T {
        of[self.below(of.len() as u32) as usize]
    }
}

const ROWS: u32 = 24;
const COLS: u32 = 8;

fn cell(random: &mut Random) -> CellRef {
    CellRef::new(random.below(ROWS), random.below(COLS))
}

fn range(random: &mut Random) -> CellRange {
    let start = cell(random);
    let end = CellRef::new(start.row + random.below(6), start.col + random.below(3));
    CellRange::new(start, end)
}

/// A reference to one cell, with or without `$` and a sheet.
fn one(random: &mut Random, sheets: &[String]) -> String {
    let at = cell(random);
    let (col, row) = (kernova_sheet::column_name(at.col), at.row + 1);
    let place = match random.below(6) {
        0 => format!("${col}${row}"),
        1 => format!("{col}${row}"),
        2 => format!("${col}{row}"),
        _ => format!("{col}{row}"),
    };
    on_sheet(random, sheets, place)
}

fn on_sheet(random: &mut Random, sheets: &[String], place: String) -> String {
    if random.below(5) == 0 {
        let sheet = &sheets[random.below(sheets.len() as u32) as usize];
        format!("{sheet}!{place}")
    } else {
        place
    }
}

fn many(random: &mut Random, sheets: &[String]) -> String {
    let range = range(random);
    let place = match random.below(8) {
        0 => format!(
            "{}:{}",
            kernova_sheet::column_name(range.start.col),
            kernova_sheet::column_name(range.end.col)
        ),
        1 => format!("{}:{}", range.start.row + 1, range.end.row + 1),
        2 => format!(
            "${}${}:{}",
            kernova_sheet::column_name(range.start.col),
            range.start.row + 1,
            range.end
        ),
        _ => format!("{}:{}", range.start, range.end),
    };
    on_sheet(random, sheets, place)
}

fn formula(random: &mut Random, sheets: &[String]) -> String {
    let mut a = || one(random, sheets);
    let (x, y) = (a(), a());
    let (many1, many2) = (many(random, sheets), many(random, sheets));
    // Whole rows and columns take these a while.
    let mut block = || {
        let range = range(random);
        on_sheet(random, sheets, format!("{}:{}", range.start, range.end))
    };
    let (block1, block2) = (block(), block());
    let n = random.below(5) + 1;
    match random.below(46) {
        0..=5 => format!("={x}+{y}"),
        6 => format!("=IF({x}>{y},{x},{n})"),
        7..=9 => format!("=SUM({many1})"),
        10 => format!("=SUM({many1},{many2},{x})"),
        11 => format!("=COUNTIF({many1},\">{n}\")"),
        12 => format!("=SUMIF({many1},\">{n}\",{x})"),
        13 => format!("=VLOOKUP({x},{many1},1,FALSE)"),
        14 => format!("=INDEX({many1},{n},1)"),
        15 => format!("=SUM({x}:INDEX({many1},{n},1))"),
        16 => format!("=SUM(OFFSET({x},{n},0,2,2))"),
        17 => format!("=INDIRECT(\"B\"&{n})+{x}"),
        18 => format!("=SEQUENCE({n},2,{x})"),
        19 => format!("={many1}*2"),
        20 => format!("=SORT({many1})"),
        21 => format!("=UNIQUE({many1})"),
        22 => format!("=FILTER({many1},INDEX({many1},0,1)>{n},\"无\")"),
        23 => format!("=SUM({x}#)"),
        24 => format!("={x}&\"/\"&{y}"),
        25 => format!("=率*{x}"),
        26 => format!("=SUM(表)+{n}"),
        27 => format!("=SUBTOTAL(109,{many1})"),
        28 => format!("=SUBTOTAL(9,{many1})"),
        29 => format!("=ROW()+COLUMN({x})"),
        30 => format!("=LET(a,{x},b,{y},a*b)"),
        31 => format!("=MAX({many1})-MIN({many2})"),
        32 => format!("=IFERROR({x}/{y},{n})"),
        33 => format!("=SUM(IF({x}>{n},{block1},{block2}))"),
        34 => format!("=SUM(CHOOSE({n},{block1},{x},{y}))"),
        35 => format!("=SUMPRODUCT(({block1}>{n})*1)"),
        36 => format!("=XLOOKUP({x},{block1},{block1},{y},-1)"),
        37 => format!("=SUM(MAP({block1},LAMBDA(v,IF(ISNUMBER(v),v+{x},0))))"),
        38 => format!("=@{many1}"),
        39 => format!("=ROWS({many1})+COLUMNS({many2})"),
        40 => format!("=IFERROR(SUM(INDIRECT({x}&\"\")),{y})"),
        41 => format!("=SUMIFS({many1},{many1},\">{n}\")"),
        42 => format!("=DSUM({block1},1,{block2})"),
        43 => format!("=VSTACK({block1},{block2})"),
        44 => format!("=SUM(第二:Sheet1!B{n}:C9)"),
        _ => format!("=TRANSPOSE({many1})"),
    }
}

fn input(random: &mut Random, sheets: &[String]) -> String {
    match random.below(10) {
        0..=3 => random.below(9).to_string(),
        4 => random.one(&["甲", "乙", "x", "B4", "TRUE"]).to_owned(),
        _ => formula(random, sheets),
    }
}

type Shown = BTreeMap<(u64, CellRef), Value>;

/// Everything the sheets show, and where arrays are spilled.
fn shown(wb: &Workbook) -> (Shown, Vec<(u64, CellRange)>) {
    let mut values = Shown::new();
    let mut spills = Vec::new();
    for sheet in wb.sheets() {
        for (at, _) in sheet.cells() {
            values.insert((sheet.id().0, at), wb.value(sheet.id(), at));
        }
        for range in wb.spills(sheet.id()) {
            spills.push((sheet.id().0, range));
            let part = CellRange::new(
                range.start,
                CellRef::new(range.end.row.min(60), range.end.col.min(40)),
            );
            for at in part.iter() {
                values.insert((sheet.id().0, at), wb.value(sheet.id(), at));
            }
        }
    }
    spills.sort_unstable();
    (values, spills)
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a == b || (a - b).abs() <= a.abs() * 1e-12,
        _ => a == b,
    }
}

/// Fails, saying what differs, if a workbook does not show what it shows
/// with every formula calculated again.
fn check(wb: &Workbook, what: &str) {
    let now = shown(wb);
    // What was spilled is not in it.
    let text = serde_json::to_string(wb).unwrap();
    let all: Workbook = serde_json::from_str(&text).unwrap();
    let right = shown(&all);
    if std::env::var("SHOW").is_ok() && now.0 != right.0 {
        println!("== everything calculated again");
        for ((sheet, at), value) in &right.0 {
            println!("{sheet} {at} {}", value.display());
        }
        println!("{:?}", right.1);
    }
    let differ: Vec<String> = right
        .0
        .iter()
        .chain(&now.0)
        .filter_map(|((sheet, at), _)| {
            let empty = Value::Empty;
            let a = now.0.get(&(*sheet, *at)).unwrap_or(&empty);
            let b = right.0.get(&(*sheet, *at)).unwrap_or(&empty);
            let text = wb
                .sheet(SheetId(*sheet))
                .and_then(|sheet| sheet.cell(*at))
                .and_then(|cell| cell.formula_text());
            (!same(a, b)).then(|| format!("{sheet} {at} ={text:?}: {a:?} should be {b:?}"))
        })
        .collect();
    if !differ.is_empty() && std::env::var("SHOW").is_ok() {
        for sheet in wb.sheets() {
            println!("== {} {}", sheet.id().0, sheet.name());
            for (at, cell) in sheet.cells() {
                if let Some(text) = cell.formula_text() {
                    println!("{at} ={text}  {}", wb.display(sheet.id(), at));
                } else {
                    println!("{at} {}", wb.display(sheet.id(), at));
                }
            }
            for range in wb.spills(sheet.id()) {
                println!("spill {range:?}");
            }
        }
    }
    assert!(differ.is_empty(), "after {what}:\n{}", differ.join("\n"));
    assert_eq!(now.1, right.1, "after {what}");
}

fn one_edit(random: &mut Random, wb: &mut Workbook, history: &mut History) -> String {
    let sheets: Vec<String> = wb
        .sheets()
        .iter()
        .map(|sheet| sheet.name().to_owned())
        .collect();
    let sheet = wb.sheets()[random.below(sheets.len() as u32) as usize].id();
    let kind = random.below(42);
    let (from, to) = (range(random), cell(random));
    let mut what = String::new();
    if kind == 0 {
        let undone = history.undo(wb).unwrap();
        return format!("undo: {undone:?}");
    }
    if kind == 1 {
        let redone = history.redo(wb).unwrap();
        return format!("redo: {redone:?}");
    }
    let result = wb.edit(Origin::User, |tx| match kind {
        2 | 3 => {
            what = format!("clear {from}");
            tx.clear_contents(sheet, from)
        }
        4 => {
            what = format!("insert rows at {}", to.row);
            tx.insert_rows(sheet, to.row, random.below(3) + 1)
        }
        5 => {
            what = format!("delete rows at {}", to.row);
            tx.delete_rows(sheet, to.row, random.below(2) + 1)
        }
        6 => {
            what = format!("insert columns at {}", to.col);
            tx.insert_columns(sheet, to.col, 1)
        }
        7 => {
            what = format!("delete columns at {}", to.col);
            tx.delete_columns(sheet, to.col, 1)
        }
        8 | 9 => {
            let there = random.below(sheets.len() as u32) as usize;
            let there = tx.workbook().sheets()[there].id();
            what = format!("move {from} to {to} of {there:?}");
            tx.move_range(sheet, from, there, to)
        }
        10 => {
            what = format!("sort {from}");
            let key = SortKey {
                line: from.start.col,
                descending: random.below(2) == 0,
            };
            let options = SortOptions {
                keys: vec![key],
                ..SortOptions::default()
            };
            tx.sort(sheet, from, &options)
        }
        11 => {
            let name = random.one(&["甲", "乙表", "Data", "总表"]);
            what = format!("rename to {name}");
            tx.rename_sheet(sheet, name)
        }
        12 => {
            let to = format!(
                "{}!{}",
                sheets[0],
                at("C3").offset(i64::from(from.start.row), 0).unwrap()
            );
            let to = if random.below(3) == 0 { "7".into() } else { to };
            what = format!("率 = {to}");
            tx.define_name("率", Some(&to), sheet)
        }
        13 => {
            let to = format!("{}!$A$1:$B${}", sheets[0], random.below(9) + 2);
            what = format!("表 {to}");
            tx.define_name("表", Some(&to), sheet)
        }
        14 => {
            what = format!("hide row {}", to.row);
            let height = (random.below(2) == 0).then_some(0.0);
            tx.set_row_height(sheet, to.row, height)
        }
        15 => {
            what = format!("filter {from}");
            tx.set_auto_filter(sheet, Some(from))?;
            let filter = ColumnFilter::Custom {
                first: Condition {
                    op: FilterOp::Greater,
                    value: "3".into(),
                },
                second: None,
                and: true,
            };
            tx.filter_column(sheet, from.start.col, Some(filter))
        }
        16 => {
            what = "clear the filter".into();
            tx.clear_filter(sheet)
        }
        17 => {
            what = format!("merge {from}");
            tx.merge(sheet, from)
        }
        18 => {
            what = format!("unmerge {from}");
            tx.unmerge(sheet, from)
        }
        19 if sheets.len() < 4 && random.below(2) == 0 => {
            what = format!("copy {sheet:?}");
            tx.copy_sheet(sheet, None).map(|_| ())
        }
        19 if sheets.len() < 4 => {
            what = "add a sheet".into();
            let name = format!("新{}", random.below(1000));
            tx.add_sheet(Some(&name), None).map(|_| ())
        }
        20 if sheets.len() > 2 => {
            what = format!("delete {sheet:?}");
            tx.delete_sheet(sheet)
        }
        21..=24 => {
            let text = input(random, &sheets);
            what = format!("fill {from} of {sheet:?} with {text}");
            tx.set_input(sheet, from.start, &text)?;
            tx.fill(sheet, CellRange::cell(from.start), from)
        }
        _ => {
            let text = input(random, &sheets);
            what = format!("{to} of {sheet:?}: {text}");
            tx.set_input(sheet, to, &text)
        }
    });
    if let Ok(((), transaction)) = result {
        history.record(transaction);
    } else {
        what += " (refused)";
    }
    what
}

fn run(seed: u64, edits: usize) {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut wb = Workbook::new();
    let mut history = History::default();
    wb.edit(Origin::User, |tx| {
        let second = tx.add_sheet(Some("第二"), None)?;
        tx.define_name("率", Some("3"), second)?;
        tx.define_name("表", Some("Sheet1!$A$1:$B$5"), second)
    })
    .unwrap();
    // Some with other options, whose results depend on what was before:
    // those are only the same again once the options are the usual ones.
    let usual = Calculation::default();
    let options = Calculation {
        manual: seed % 5 == 2,
        iterate: seed % 5 == 3,
        iterations: 20,
        ..usual
    };
    for i in 0..edits {
        wb.set_calculation(options);
        let before = format!("seed {seed}, edit {i}");
        let what = one_edit(&mut random, &mut wb, &mut history);
        if options == usual || i % 10 == 9 {
            wb.set_calculation(usual);
            check(&wb, &format!("{before}: {what}"));
        }
    }
}

#[test]
fn some_random_edits_leave_what_recalculating_everything_gives() {
    for seed in 1..=12 {
        run(seed, 100);
    }
}

#[test]
#[ignore = "takes a while"]
fn ten_thousand_random_edits_leave_what_recalculating_everything_gives() {
    let from: u64 = std::env::var("SEED").map_or(100, |seed| seed.parse().unwrap());
    for seed in from..from + 50 {
        if std::env::var("ONLY").is_ok_and(|only| only != seed.to_string()) {
            continue;
        }
        run(seed, 200);
    }
}

#[test]
fn criteria_that_are_formulas_are_followed() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    let set = |wb: &mut Workbook, cell: &str, text: &str| {
        wb.edit(Origin::User, |tx| tx.set_input(sheet, at(cell), text))
            .unwrap();
    };
    for (i, amount) in [5, 6, 7].into_iter().enumerate() {
        set(&mut wb, &format!("A{}", i + 2), &amount.to_string());
    }
    set(&mut wb, "A1", "数量");
    set(&mut wb, "C2", "=A2>$H$1");
    set(&mut wb, "H1", "5");
    set(&mut wb, "E1", "=DSUM(A1:A4,1,C1:C2)");
    set(&mut wb, "E2", "=E1*2");
    assert_eq!(wb.display(sheet, at("E2")), "26");
    // Only the criteria read this cell, and what the one in its own cell
    // says stays the same.
    set(&mut wb, "H1", "6");
    assert_eq!(wb.display(sheet, at("C2")), "FALSE");
    assert_eq!(wb.display(sheet, at("E2")), "14");
}

#[test]
fn arrays_spill_and_make_room() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    let set = |wb: &mut Workbook, cell: &str, text: &str| {
        wb.edit(Origin::User, |tx| tx.set_input(sheet, at(cell), text))
            .unwrap();
    };
    let shows = |wb: &Workbook, cell: &str| wb.display(sheet, at(cell));
    set(&mut wb, "A1", "=SEQUENCE(3,2)");
    set(&mut wb, "D1", "=SUM(A1#)");
    set(&mut wb, "D2", "=B3*10");
    assert_eq!(shows(&wb, "B3"), "6");
    assert_eq!(shows(&wb, "D1"), "21");
    assert_eq!(shows(&wb, "D2"), "60");
    assert_eq!(wb.spill_at(sheet, at("B2")), Some("A1:B3".parse().unwrap()));
    // Something in the way.
    set(&mut wb, "B2", "x");
    assert_eq!(wb.value(sheet, at("A1")), Value::Error(CellError::Spill));
    assert_eq!(shows(&wb, "B3"), "");
    assert_eq!(shows(&wb, "D1"), "#SPILL!");
    assert_eq!(shows(&wb, "D2"), "0");
    // And out of it.
    set(&mut wb, "B2", "");
    assert_eq!(shows(&wb, "D1"), "21");
    assert_eq!(shows(&wb, "D2"), "60");
    // One that wants what another has waits for it.
    set(&mut wb, "B4", "=SEQUENCE(1,3)");
    set(&mut wb, "B1", "");
    set(&mut wb, "A1", "=SEQUENCE(5)");
    assert_eq!(shows(&wb, "A5"), "5");
    set(&mut wb, "A1", "=SEQUENCE(5,2)");
    assert_eq!(shows(&wb, "A1"), "#SPILL!");
    set(&mut wb, "B4", "");
    assert_eq!(shows(&wb, "B5"), "10");
    // One that reads what it covers goes round in a circle.
    set(&mut wb, "F1", "=F2:F4+1");
    assert_eq!(wb.value(sheet, at("F1")), Value::Error(CellError::Circular));
}

fn typing(wb: &mut Workbook, cells: &[(&str, &str)]) {
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        for (cell, text) in cells {
            tx.set_input(sheet, at(cell), text)?;
        }
        Ok(())
    })
    .unwrap();
}

fn shows(wb: &Workbook, cell: &str) -> String {
    wb.display(wb.sheets()[0].id(), at(cell))
}

#[test]
fn circles_are_errors_that_can_be_found() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    typing(&mut wb, &[("C3", "=B2+1"), ("B2", "=C3+1"), ("D1", "=C3")]);
    assert_eq!(shows(&wb, "D1"), "#CIRC!");
    // What depends on a circle is not part of it.
    assert_eq!(wb.circle(), Some((sheet, at("B2"))));
    typing(&mut wb, &[("B2", "5")]);
    assert_eq!(wb.circle(), None);
    assert_eq!(shows(&wb, "D1"), "6");
    typing(&mut wb, &[("A1", "=A1")]);
    assert_eq!(wb.circle(), Some((sheet, at("A1"))));
    typing(&mut wb, &[("A1", "")]);
    assert_eq!(wb.circle(), None);
}

#[test]
fn circles_are_worked_out_again_and_again_if_asked() {
    let mut wb = Workbook::new();
    wb.set_calculation(Calculation {
        iterate: true,
        ..Calculation::default()
    });
    // Counting goes on for as often as it may.
    typing(&mut wb, &[("A1", "=A1+1")]);
    assert_eq!(shows(&wb, "A1"), "100");
    wb.calculate();
    assert_eq!(shows(&wb, "A1"), "200");
    // Interest on what is left after the interest settles: 1000/1.1.
    typing(
        &mut wb,
        &[("A1", ""), ("B1", "=1000-B2"), ("B2", "=B1*10%")],
    );
    let settled = wb.value(wb.sheets()[0].id(), at("B1"));
    let Value::Number(settled) = settled else {
        panic!("{settled:?}")
    };
    assert!((settled - 1000.0 / 1.1).abs() < 0.001, "{settled}");
    assert_eq!(wb.circle(), Some((wb.sheets()[0].id(), at("B1"))));
    // One that only goes round once its condition is met.
    typing(
        &mut wb,
        &[
            ("B1", ""),
            ("D1", "=IF(E1>0,D2+1,0)"),
            ("D2", "=D1"),
            ("F1", "=D1*2"),
        ],
    );
    assert_eq!(shows(&wb, "D1"), "0");
    typing(&mut wb, &[("E1", "1")]);
    assert_eq!(shows(&wb, "D1"), "100");
    assert_eq!(shows(&wb, "F1"), "200");
    // Without it they are errors again.
    wb.set_calculation(Calculation::default());
    assert_eq!(shows(&wb, "D1"), "#CIRC!");
}

#[test]
fn formulas_wait_if_told_to() {
    let mut wb = Workbook::new();
    typing(&mut wb, &[("A1", "1"), ("B1", "=A1*2"), ("C1", "=B1+1")]);
    wb.set_calculation(Calculation {
        manual: true,
        ..Calculation::default()
    });
    assert!(!wb.is_stale());
    typing(&mut wb, &[("A1", "5")]);
    assert_eq!((shows(&wb, "B1").as_str(), wb.is_stale()), ("2", true));
    // A formula typed is calculated, from what the others have.
    typing(&mut wb, &[("D1", "=A1+B1")]);
    assert_eq!(shows(&wb, "D1"), "7");
    assert_eq!(shows(&wb, "C1"), "3");
    wb.calculate();
    assert!(!wb.is_stale());
    assert_eq!(
        (shows(&wb, "C1"), shows(&wb, "D1")),
        ("11".into(), "15".into())
    );
    // Lines put in take the values along and calculate nothing.
    let sheet = wb.sheets()[0].id();
    typing(&mut wb, &[("A1", "6")]);
    wb.edit(Origin::User, |tx| tx.insert_rows(sheet, 0, 1))
        .unwrap();
    assert_eq!(shows(&wb, "C2"), "11");
    let mut history = History::default();
    let ((), added) = wb
        .edit(Origin::User, |tx| tx.add_sheet(None, None).map(|_| ()))
        .unwrap();
    history.record(added);
    history.undo(&mut wb).unwrap();
    // Going back to 自动 calculates what waits.
    wb.set_calculation(Calculation::default());
    assert_eq!((shows(&wb, "C2").as_str(), wb.is_stale()), ("13", false));
}
