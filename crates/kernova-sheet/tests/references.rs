//! References across sheets, what CELL says of formatted cells, and whole
//! columns: what a line of `excel-answers` has no room for.

use kernova_sheet::{CellRange, CellRef, CellStyle, HAlign, Origin, SheetId, Value, Workbook};
use std::time::{Duration, Instant};

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn text(value: &str) -> Value {
    Value::Text(value.into())
}

/// Two sheets, 销售 and `My Data`, with a name for a range of the second.
fn two_sheets() -> (Workbook, SheetId, SheetId) {
    let mut wb = Workbook::new();
    let first = wb.sheets()[0].id();
    let (second, _) = wb
        .edit(Origin::User, |tx| {
            tx.rename_sheet(first, "销售")?;
            let second = tx.add_sheet(Some("My Data"), None)?;
            for (cell, input) in [("A1", "1"), ("A2", "2"), ("A3", "3"), ("B1", "=A1*10")] {
                tx.set_input(second, at(cell), input)?;
            }
            tx.set_input(first, at("A1"), "7")?;
            tx.define_name("数据", Some("='My Data'!$A$1:$A$3"), first)?;
            Ok(second)
        })
        .unwrap();
    (wb, first, second)
}

/// What a formula gives in Z100 of a sheet.
fn value(wb: &Workbook, sheet: SheetId, formula: &str) -> Value {
    let values = wb.evaluate(sheet, at("Z100"), formula).unwrap();
    values[0][0].clone()
}

#[test]
fn references_reach_other_sheets() {
    let (wb, first, second) = two_sheets();
    for (formula, answer) in [
        ("SUM(INDIRECT(\"'My Data'!A1:A3\"))", Value::Number(6.)),
        ("SUM(INDIRECT(\"'my data'!A:A\"))", Value::Number(6.)),
        (
            "SUM(INDIRECT(\"'My Data'!R1C1:R2C1\",FALSE))",
            Value::Number(3.),
        ),
        ("INDIRECT(\"My Data!A1\")", text("#REF!")),
        ("SUM(INDIRECT(\"数据\"))", Value::Number(6.)),
        (
            "INDIRECT(ADDRESS(2,1,1,TRUE,\"My Data\"))",
            Value::Number(2.),
        ),
        ("ADDRESS(2,1,1,TRUE,\"My Data\")", text("'My Data'!$A$2")),
        ("SUM(OFFSET(数据,1,0,2))", Value::Number(5.)),
        ("SUM(OFFSET('My Data'!A1,0,0,3,2))", Value::Number(16.)),
        ("INDEX(数据,3)", Value::Number(3.)),
        ("SUM(INDEX(数据,2):INDEX(数据,3))", Value::Number(5.)),
        ("XLOOKUP(2,数据,数据)", Value::Number(2.)),
        ("FORMULATEXT('My Data'!B1)", text("=A1*10")),
        ("ISFORMULA('My Data'!B1)", Value::Bool(true)),
        ("CELL(\"address\",'My Data'!B1)", text("'My Data'!$B$1")),
        ("CELL(\"contents\",'My Data'!B1)", Value::Number(10.)),
        ("CELL(\"row\",OFFSET('My Data'!B1,4,0))", Value::Number(5.)),
        ("SHEET()", Value::Number(1.)),
        ("SHEET('My Data'!A1)", Value::Number(2.)),
        ("SHEET(\"MY DATA\")", Value::Number(2.)),
        ("SHEET(数据)", Value::Number(2.)),
        ("SHEETS()", Value::Number(2.)),
        ("SHEETS(数据)", Value::Number(1.)),
        ("INFO(\"numfile\")", Value::Number(2.)),
        ("ISREF(数据)", Value::Bool(true)),
        ("SUM(TAKE('My Data'!A1:A3,-2))", Value::Number(5.)),
    ] {
        let given = value(&wb, first, formula);
        let given = match given {
            Value::Error(_) => text(&given.display()),
            other => other,
        };
        assert_eq!(given, answer, "{formula}");
    }
    assert_eq!(value(&wb, second, "SHEET()"), Value::Number(2.));
    // The well-known way to a sheet's name.
    let name = "MID(CELL(\"filename\",A1),FIND(\"]\",CELL(\"filename\",A1))+1,31)";
    assert_eq!(value(&wb, second, name), text("My Data"));
    assert_eq!(value(&wb, first, name), text("销售"));
}

#[test]
fn indirect_and_offset_see_what_changes_in_their_cells() {
    let (mut wb, first, second) = two_sheets();
    wb.edit(Origin::User, |tx| {
        tx.set_input(first, at("C1"), "='My Data'!A1")?;
        tx.set_input(first, at("B2"), "=INDIRECT(\"'My Data'!A1\")*2")?;
        tx.set_input(first, at("B3"), "=OFFSET('My Data'!B1,0,-1)+1")
    })
    .unwrap();
    assert_eq!(wb.value(first, at("B2")), Value::Number(2.));
    wb.edit(Origin::User, |tx| tx.set_input(second, at("A1"), "50"))
        .unwrap();
    assert_eq!(wb.value(first, at("B2")), Value::Number(100.));
    assert_eq!(wb.value(first, at("B3")), Value::Number(51.));
    // A sheet that goes takes what was found on it along.
    wb.edit(Origin::User, |tx| tx.delete_sheet(second)).unwrap();
    assert_eq!(wb.value(first, at("B2")).display(), "#REF!");
}

#[test]
fn indirect_to_its_own_cell_goes_in_a_circle() {
    let (mut wb, first, _) = two_sheets();
    wb.edit(Origin::User, |tx| {
        tx.set_input(first, at("D1"), "=INDIRECT(\"D1\")+1")?;
        tx.set_input(first, at("D2"), "=SUM(OFFSET(D1,0,0,3))")
    })
    .unwrap();
    assert!(matches!(wb.value(first, at("D1")), Value::Error(_)));
    assert!(matches!(wb.value(first, at("D2")), Value::Error(_)));
}

#[test]
fn cell_tells_how_a_cell_looks() {
    let (mut wb, first, _) = two_sheets();
    wb.edit(Origin::User, |tx| {
        let mut look = |cell: &str, input: &str, style: CellStyle| {
            tx.set_input(first, at(cell), input)?;
            let range = CellRange {
                start: at(cell),
                end: at(cell),
            };
            tx.set_style(first, range, style)
        };
        let format = |code: &str| CellStyle {
            number_format: Some(code.into()),
            ..CellStyle::default()
        };
        look("B1", "-1", format("#,##0.00_);[Red](#,##0.00)"))?;
        look("B2", "1", format("(0)"))?;
        look("B3", "46378", format("yyyy\"年\"m\"月\"d\"日\""))?;
        let align = |h_align| CellStyle {
            h_align,
            ..CellStyle::default()
        };
        look("B4", "右", align(HAlign::Right))?;
        look("B5", "中", align(HAlign::Center))?;
        look("B6", "填", align(HAlign::Fill))?;
        tx.set_column_width(first, 1, Some(20.4))
    })
    .unwrap();
    for (formula, answer) in [
        ("CELL(\"format\",B1)", text(",2-")),
        ("CELL(\"color\",B1)", Value::Number(1.)),
        ("CELL(\"parentheses\",B1)", Value::Number(0.)),
        ("CELL(\"format\",B2)", text("F0()")),
        ("CELL(\"parentheses\",B2)", Value::Number(1.)),
        ("CELL(\"format\",B3)", text("D4")),
        ("CELL(\"prefix\",B4)", text("\"")),
        ("CELL(\"prefix\",B5)", text("^")),
        ("CELL(\"prefix\",B6)", text("\\")),
        ("INDEX(CELL(\"width\",B1),1)", Value::Number(20.)),
        ("INDEX(CELL(\"width\",B1),2)", Value::Bool(false)),
    ] {
        assert_eq!(value(&wb, first, formula), answer, "{formula}");
    }
}

/// Functions that take references go through several of them one by one,
/// which is how formulas sum the same cells of many sheets.
#[test]
fn several_references_are_gone_through_one_by_one() {
    let (wb, first, _) = two_sheets();
    let names = "\"'\"&{\"销售\",\"My Data\"}&\"'!A:A\"";
    for (formula, answer) in [
        (format!("SUM(SUMIF(INDIRECT({names}),\">1\"))"), 12.),
        (format!("SUM(COUNTIF(INDIRECT({names}),\">1\"))"), 3.),
        (
            format!("SUM(SUMIFS(INDIRECT({names}),INDIRECT({names}),\"<3\"))"),
            3.,
        ),
        (
            "SUM(COUNTIF(OFFSET('My Data'!A1,0,0,{1;2;3}),\">1\"))".into(),
            3.,
        ),
        ("SUM(N(OFFSET('My Data'!A1,{0;2},0)))".into(), 4.),
        ("SUM(OFFSET('My Data'!A1,{0;2},0))".into(), 4.),
        ("SUM(INDEX('My Data'!A1:A3,{1;3}))".into(), 4.),
        ("SUM(INDEX('My Data'!A1:A3,{1;3})*2)".into(), 8.),
        ("ROWS(VSTACK(INDEX('My Data'!A1:A3,{1;3}),9))".into(), 3.),
        ("COLUMNS(INDIRECT({\"A1\",\"A2\"}))".into(), 2.),
    ] {
        let given = value(&wb, first, &formula);
        assert_eq!(given, Value::Number(answer), "{formula}");
    }
    let spread = wb
        .evaluate(first, at("Z100"), "OFFSET('My Data'!A1,{0;1;2},0)")
        .unwrap();
    let column = [1., 2., 3.].map(|n| vec![Value::Number(n)]);
    assert_eq!(spread, column);
}

/// Whole columns are over a million rows; nothing may go through them one
/// by one.
#[test]
fn whole_columns_are_quick() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        for row in 0..500u32 {
            let key = f64::from(row * 7 % 500);
            tx.set_value(sheet, CellRef::new(row, 0), Value::Number(key))?;
            tx.set_value(sheet, CellRef::new(row, 1), text(&format!("k{}", row % 5)))?;
            tx.set_value(sheet, CellRef::new(row, 2), Value::Number(1.))?;
        }
        Ok(())
    })
    .unwrap();
    let total = Value::Number(500.);
    for (formula, answer) in [
        ("VLOOKUP(499,A:C,3,FALSE)", Value::Number(1.)),
        ("XLOOKUP(499,A:A,C:C)", Value::Number(1.)),
        ("XLOOKUP(499.5,A:A,A:A,,-1)", Value::Number(499.)),
        ("XMATCH(\"k4\",B:B,0,-1)", total.clone()),
        ("MATCH(\"k*\",B:B,0)", Value::Number(1.)),
        ("SUM(SORT(A:C,1,-1))", Value::Number(124750. + 500.)),
        ("TAKE(SORT(A:A,1,-1),1)", Value::Number(499.)),
        ("TAKE(SORTBY(A:B,A:A),1,1)", Value::Number(0.)),
        ("SUM(FILTER(C:C,B:B=\"k1\"))", Value::Number(100.)),
        ("ROWS(UNIQUE(B:B))", Value::Number(6.)),
        ("ROWS(TOCOL(A:C,1))", Value::Number(1500.)),
        ("SUM(TRIMRANGE(A:C))", Value::Number(124750. + 500.)),
        ("ROWS(TRIMRANGE(A:XFD))", total.clone()),
        ("SUM(HSTACK(A:A,C:C))", Value::Number(124750. + 500.)),
        ("SUM(CHOOSECOLS(A:C,3))", total.clone()),
        ("SUM(DROP(C:C,100))", Value::Number(400.)),
        ("SUM(TRANSPOSE(C:C))", total.clone()),
        ("ROWS(GROUPBY(B:B,C:C,SUM,0))", Value::Number(7.)),
        ("SUM(GROUPBY(B:B,C:C,SUM,0,0))", total.clone()),
        (
            "SUM(PIVOTBY(B:B,C:C,C:C,SUM,0,0,,0,,B:B<>\"\"))",
            Value::Number(501.),
        ),
        ("SUM(INDEX(A:C,0,3))", total.clone()),
        ("SUM(OFFSET(A:A,0,2))", total.clone()),
        ("SUM(N(ISFORMULA(A:A)))", Value::Number(0.)),
        ("SUMPRODUCT(N(ISNUMBER(A:A)))", total.clone()),
        ("SUM(INDIRECT(\"C:C\"))", total.clone()),
        ("ROWS(FORMULATEXT(A:A))", Value::Number(1048576.)),
    ] {
        let start = Instant::now();
        assert_eq!(value(&wb, sheet, formula), answer, "{formula}");
        let took = start.elapsed();
        assert!(took < Duration::from_secs(5), "{formula}: {took:?}");
    }
}

/// Formulas filled down beside a long list, each looking in all of it.
#[test]
fn lookups_filled_down_a_column_are_quick() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    let start = Instant::now();
    wb.edit(Origin::User, |tx| {
        for row in 0..5000u32 {
            let name = text(&format!("产品{}", row * 7919 % 5000));
            tx.set_value(sheet, CellRef::new(row, 0), name)?;
            tx.set_value(sheet, CellRef::new(row, 1), Value::Number(f64::from(row)))?;
            let formula = match row % 3 {
                0 => format!("=VLOOKUP(\"产品{row}\",A:B,2,FALSE)"),
                1 => format!("=INDEX(B:B,MATCH(\"产品{row}\",A:A,0))"),
                _ => format!("=XLOOKUP(\"产品{row}\",A:A,B:B)"),
            };
            tx.set_input(sheet, CellRef::new(row, 3), &formula)?;
        }
        Ok(())
    })
    .unwrap();
    for row in [0u32, 1, 2, 777, 4999] {
        let Value::Number(place) = wb.value(sheet, CellRef::new(row, 3)) else {
            panic!("row {row}");
        };
        assert_eq!(place as u32 * 7919 % 5000, row);
    }
    let took = start.elapsed();
    assert!(took < Duration::from_secs(20), "{took:?}");
}

/// Arguments far past what fits give an error, not a wait or a crash.
#[test]
fn huge_arguments_are_refused() {
    let wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    for formula in [
        "EXPAND(1,1048576,16384)",
        "EXPAND(1,1E300,1E300)",
        "TOCOL(A:XFD)",
        "HSTACK(A:XFD,1)",
        "VSTACK(A:XFD,1,A:XFD)",
        "SORT(A:XFD,1,,TRUE)",
        "WRAPROWS(A:A,1E300)",
        "WRAPCOLS(A:A,3)",
        "CHOOSEROWS(A:XFD,1E300)",
        "TAKE(A:XFD,1E300,-1E300)",
        "DROP(A:XFD,-1E300)",
        "INDEX(A:A,1E300)",
        "OFFSET(A1,1E300,-1E300)",
        "OFFSET(A1,0,0,1E300)",
        "INDIRECT(\"R1E300C1\",FALSE)",
        "INDIRECT(\"R99999999999999999999C1\",FALSE)",
        "INDIRECT(\"R[99999999999]C[-99999999999]\",FALSE)",
        "INDIRECT(REPT(\"(\",9999))",
        "ADDRESS(1E300,1)",
        "CHOOSE(1E300,1)",
        "XMATCH(1,A:XFD)",
        "UNIQUE(A:XFD)",
        "FILTER(A:XFD,A:A=1)",
        "GROUPBY(A:XFD,A:A,SUM)",
        "PIVOTBY(A:A,A:XFD,A:A,SUM)",
        "GROUPBY(A:A,A:XFD,SUM,,,1E300)",
        "FILTERXML(REPT(\"<a>\",5000),\"//a\")",
        "FILTERXML(REPT(\"<a>\",3000)&REPT(\"</a>\",3000),\"//a//a//a//a\")",
        "FILTERXML(\"<a/>\",REPT(\"(\",9999))",
        "FILTERXML(\"<a/>\",REPT(\"//*\",5000))",
        "DSUM(A:XFD,1E300,A:XFD)",
        "DCOUNTA(A:XFD,1,A:B)",
        "ISEVEN(1E300)",
        "TRIMRANGE(A:XFD)",
        "ISFORMULA(A:XFD)",
        "TRANSPOSE(A:XFD)",
        "N(A:XFD)",
        "TYPE(A:XFD)",
    ] {
        let start = Instant::now();
        wb.evaluate(sheet, at("Z100"), &format!("ROWS({formula})"));
        let took = start.elapsed();
        assert!(took < Duration::from_secs(10), "{formula}: {took:?}");
    }
}

/// Functions called with whatever comes, by a fixed run of chance: none may
/// panic.
#[test]
fn odd_arguments_crash_nothing() {
    const ARGUMENTS: [&str; 40] = [
        "",
        "1",
        "0",
        "-1",
        "2.7",
        "1E300",
        "-1E300",
        "TRUE",
        "\"\"",
        "\"a\"",
        "\"*\"",
        "\"~\"",
        "\"A1:B2\"",
        "\"R1C1\"",
        "#N/A",
        "A1",
        "A1:B4",
        "A1:C9",
        "(A1,B2:C3)",
        "{1,2;3,4}",
        "{1;2;3}",
        "{\"a\",\"b\",\"c\"}",
        "{1,#N/A,TRUE,\"x\"}",
        "B1:B9",
        "C1:C9",
        "SUM",
        "LAMBDA(x,x)",
        "LAMBDA(x,y,SUM(x)/SUM(y))",
        "HSTACK(SUM,COUNT)",
        "VSTACK(SUM,COUNTA)",
        "HSTACK(LAMBDA(x,x),\"n\")",
        "OFFSET(A1,{0;1},0)",
        "INDEX(A1:C9,0,{1,2})",
        "\"<a><b>1</b></a>\"",
        "\"//b\"",
        "XFD1048576",
        "3",
        "-2",
        "{0;1;1;0;1;1;1;1;1}",
        "\"address\"",
    ];
    const FUNCTIONS: &str = "ADDRESS AREAS CHOOSE CHOOSECOLS CHOOSEROWS COLUMN COLUMNS DROP \
        EXPAND FILTER FORMULATEXT GETPIVOTDATA GROUPBY HLOOKUP INDEX HSTACK HYPERLINK IMAGE \
        INDIRECT LOOKUP MATCH OFFSET PIVOTBY ROW ROWS SORT SORTBY TAKE TOCOL TOROW TRANSPOSE \
        TRIMRANGE UNIQUE VLOOKUP VSTACK WRAPCOLS WRAPROWS XLOOKUP XMATCH DAVERAGE DCOUNT DGET \
        DMAX DPRODUCT DSTDEV DVARP CELL ERROR.TYPE INFO ISBLANK ISEVEN ISFORMULA ISREF N SHEET \
        SHEETS TYPE FIELDVALUE FORMATNUMBER ENCODEURL FILTERXML WEBSERVICE GROUPBY PIVOTBY";
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    let rows = ["甲", "1", "x", "乙", "3", "=1/0", "a", "TRUE", "5"];
    wb.edit(Origin::User, |tx| {
        for row in 0..9u32 {
            for col in 0..3u32 {
                let input = rows[((row * 3 + col * 5) % 9) as usize];
                tx.set_input(sheet, CellRef::new(row, col), input)?;
            }
        }
        Ok(())
    })
    .unwrap();
    let functions: Vec<&str> = FUNCTIONS.split_whitespace().collect();
    let mut state = 20_261_222u64;
    let mut pick = |count: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % count as u64) as usize
    };
    for _ in 0..4000 {
        let name = functions[pick(functions.len())];
        let count = pick(9);
        let arguments: Vec<&str> = (0..count)
            .map(|_| ARGUMENTS[pick(ARGUMENTS.len())])
            .collect();
        let formula = format!("{name}({})", arguments.join(","));
        wb.evaluate(sheet, at("Z100"), &formula);
    }
}
