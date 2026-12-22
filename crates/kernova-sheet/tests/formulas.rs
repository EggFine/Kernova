//! Formula reading, printing and evaluation, checked against what Excel
//! gives.

use kernova_sheet::formula::parse;
use kernova_sheet::{CellError, CellRef, Origin, Value, Workbook};

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

/// A workbook whose first sheet holds `cells` (as typed), and the value
/// of `formula` typed into Z100.
fn eval_with(cells: &[(&str, &str)], formula: &str) -> Value {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        for (place, input) in cells {
            tx.set_input(sheet, at(place), input)?;
        }
        tx.set_input(sheet, at("Z100"), &format!("={formula}"))
    })
    .unwrap();
    wb.value(sheet, at("Z100"))
}

const DATA: &[(&str, &str)] = &[
    ("A1", "1"),
    ("A2", "2"),
    ("A3", "3"),
    ("A4", "apple"),
    ("A5", "TRUE"),
    ("B1", "10"),
    ("B2", "20"),
    ("B3", "30"),
    ("B4", "40"),
    ("C1", "banana"),
    ("C2", "Apple"),
    ("C3", "cherry"),
    ("C4", ""),
    ("D1", "'5"),
];

fn eval(formula: &str) -> Value {
    eval_with(DATA, formula)
}

fn n(x: f64) -> Value {
    Value::Number(x)
}

fn t(s: &str) -> Value {
    Value::Text(s.into())
}

fn e(error: CellError) -> Value {
    Value::Error(error)
}

#[test]
fn printing_gives_the_formula_back() {
    for text in [
        "1+2*3",
        "(1+2)*3",
        "-A1^2",
        "A1%",
        "SUM(A1:B3,$C$1,Sheet2!A1)",
        "'My Sheet'!A1:B2",
        "'工作表 1'!$A$1",
        "IF(A1>=2,\"yes\",\"say \"\"no\"\"\")",
        "A:A",
        "$1:$3",
        "B$2:$C3",
        "IF(A1,,1)",
        "#N/A",
        "TRUE&FALSE",
        "1E+300*10",
        "SUM()",
        "A1<>B1",
        "Sheet1!#REF!",
        "{1,-2.5;\"a\",TRUE;#N/A,0}",
        "SUM((A1,B2:C3))",
        "A1:C3 B2",
        "A1:INDEX(B:B,5)",
        "@A1:A3",
        "A1#",
        "SUM(一月:三月!B2)",
        "SUM('1 月:3 月'!B2)",
        "LAMBDA(x,[y],x+y)(1,2)",
        "LET(单价,2,单价*3)",
    ] {
        let expr = parse(text).unwrap_or_else(|error| panic!("{text}: {error}"));
        let printed = expr.to_text();
        let expected = if text == "Sheet1!#REF!" {
            "#REF!"
        } else {
            text
        };
        if text.contains("E+300") {
            assert_eq!(parse(&printed).unwrap(), expr);
            continue;
        }
        assert_eq!(printed, expected, "{text}");
        assert_eq!(parse(&printed).unwrap(), expr, "{text}");
    }
    // Spaces, case and `_xlfn.` are normalised.
    assert_eq!(parse("= sum( a1 , 2 )").unwrap().to_text(), "SUM(A1,2)");
    assert_eq!(parse("_xlfn.CONCAT(A1)").unwrap().to_text(), "CONCAT(A1)");
    assert_eq!(
        parse("CONCAT(A1)").unwrap().to_file_text(),
        "_xlfn.CONCAT(A1)"
    );
    // Files write newer things as functions, and mark LAMBDA's names.
    for (text, file) in [
        ("@A1:A3", "_xlfn.SINGLE(A1:A3)"),
        ("SUM(A1#)", "SUM(_xlfn.ANCHORARRAY(A1))"),
        ("LET(x,1,x+y)", "_xlfn.LET(_xlpm.x,1,_xlpm.x+y)"),
        (
            "LAMBDA(x,[f],f(x))(1)",
            "_xlfn.LAMBDA(_xlpm.x,_xlop.f,_xlpm.f(_xlpm.x))(1)",
        ),
        ("BYROW(A1:B2,SUM)", "_xlfn.BYROW(A1:B2,_xleta.SUM)"),
    ] {
        let expr = parse(text).unwrap();
        assert_eq!(expr.to_text(), text);
        assert_eq!(expr.to_file_text(), file);
        assert_eq!(parse(file).unwrap(), expr, "{file}");
    }
    // LOG10 and the like are functions, not cells.
    assert_eq!(parse("LOG10(100)").unwrap().to_text(), "LOG10(100)");
}

#[test]
fn bad_and_unsupported_formulas_are_refused() {
    for text in [
        "1+",
        "SUM(1",
        "\"abc",
        "A1:",
        "(1",
        "1)",
        "",
        "{1,2",
        "{1,2;3}",
        "{A1}",
        "(A1,1)",
        "Table1[Col]",
        "[1]Sheet1!A1",
    ] {
        assert!(parse(text).is_err(), "{text}");
    }
    let deep = "(".repeat(200) + "1" + &")".repeat(200);
    assert!(parse(&deep).is_err());
}

#[test]
fn arithmetic_and_coercion() {
    assert_eq!(eval("1+2*3"), n(7.0));
    assert_eq!(eval("-2^2"), n(4.0));
    assert_eq!(eval("2^3^2"), n(64.0));
    assert_eq!(eval("50%"), n(0.5));
    assert_eq!(eval("1/0"), e(CellError::Div0));
    assert_eq!(eval("\"3\"+1"), n(4.0));
    assert_eq!(eval("\"a\"+1"), e(CellError::Value));
    assert_eq!(eval("TRUE+1"), n(2.0));
    assert_eq!(eval("A1+E99"), n(1.0));
    assert_eq!(eval("E99"), n(0.0));
    assert_eq!(eval("D1*2"), n(10.0));
    assert_eq!(eval("\"a\"&1&TRUE"), t("a1TRUE"));
    assert_eq!(eval("1/3&\"\""), t("0.333333333333333"));
    assert_eq!(eval("0^0"), e(CellError::Num));
    // Excel knows the odd roots of negative numbers, but no other powers.
    assert_eq!(eval("(-8)^(1/3)"), n(-2.0));
    assert_eq!(eval("(-8)^(2/3)"), e(CellError::Num));
    assert_eq!(eval("A1:A3"), n(1.0));
    assert_eq!(eval("0.1+0.2=0.3"), Value::Bool(true));
    assert_eq!(eval("1.1-1-0.1"), n(0.0));
    assert_eq!(eval("(1.1-1-0.1)"), n(8.326672684688674e-17));
    assert_eq!(eval("#N/A+1"), e(CellError::Na));
    assert_eq!(eval("FOO(1)"), e(CellError::Name));
    assert_eq!(eval("myname"), e(CellError::Name));
    assert_eq!(eval("Nope!A1"), e(CellError::Ref));
}

#[test]
fn comparisons() {
    assert_eq!(eval("\"abc\"=\"ABC\""), Value::Bool(true));
    assert_eq!(eval("\"a\"<\"b\""), Value::Bool(true));
    assert_eq!(eval("1<\"a\""), Value::Bool(true));
    assert_eq!(eval("\"z\"<TRUE"), Value::Bool(true));
    assert_eq!(eval("E99=0"), Value::Bool(true));
    assert_eq!(eval("E99=\"\""), Value::Bool(true));
    assert_eq!(eval("2<>2"), Value::Bool(false));
}

#[test]
fn aggregates() {
    assert_eq!(eval("SUM(A1:A5)"), n(6.0));
    assert_eq!(eval("SUM(A1:A3,10,TRUE,\"2\")"), n(19.0));
    assert_eq!(eval("SUM(\"x\")"), e(CellError::Value));
    assert_eq!(eval("SUM(A:A)"), n(6.0));
    assert_eq!(eval("SUM(1:3)"), n(66.0));
    assert_eq!(eval("AVERAGE(A1:A5)"), n(2.0));
    assert_eq!(eval("AVERAGE(C1:C3)"), e(CellError::Div0));
    assert_eq!(eval("MIN(A1:B4)"), n(1.0));
    assert_eq!(eval("MAX(A1:B4)"), n(40.0));
    assert_eq!(eval("MAX(C1:C3)"), n(0.0));
    assert_eq!(eval("COUNT(A1:D4)"), n(7.0));
    assert_eq!(eval("COUNT(1,\"2\",\"x\",TRUE)"), n(3.0));
    assert_eq!(eval("COUNTA(A1:D4)"), n(12.0));
    assert_eq!(eval("COUNTBLANK(A1:D4)"), n(4.0));
    assert_eq!(eval("PRODUCT(A1:A3,2)"), n(12.0));
    assert_eq!(eval("SUMPRODUCT(A1:A3,B1:B3)"), n(140.0));
    assert_eq!(eval("SUMPRODUCT(A1:A3,B1:B2)"), e(CellError::Value));
}

#[test]
fn rounding_and_math() {
    assert_eq!(eval("ROUND(2.675,2)"), n(2.68));
    assert_eq!(eval("ROUND(-2.5,0)"), n(-3.0));
    assert_eq!(eval("ROUND(1234.5,-2)"), n(1200.0));
    assert_eq!(eval("ROUNDUP(3.14159,2)"), n(3.15));
    assert_eq!(eval("ROUNDUP(-3.14159,2)"), n(-3.15));
    assert_eq!(eval("ROUNDDOWN(3.999,0)"), n(3.0));
    assert_eq!(eval("INT(-3.5)"), n(-4.0));
    assert_eq!(eval("ABS(-3)"), n(3.0));
    assert_eq!(eval("MOD(10,3)"), n(1.0));
    assert_eq!(eval("MOD(-10,3)"), n(2.0));
    assert_eq!(eval("MOD(10,-3)"), n(-2.0));
    assert_eq!(eval("MOD(1,0)"), e(CellError::Div0));
    assert_eq!(eval("POWER(2,10)"), n(1024.0));
    assert_eq!(eval("SQRT(16)"), n(4.0));
    assert_eq!(eval("SQRT(-1)"), e(CellError::Num));
}

#[test]
fn conditional_aggregates() {
    assert_eq!(eval("SUMIF(A1:A3,\">1\")"), n(5.0));
    assert_eq!(eval("SUMIF(A1:A3,\">1\",B1:B3)"), n(50.0));
    assert_eq!(eval("SUMIF(C1:C3,\"*an*\",B1:B3)"), n(10.0));
    assert_eq!(eval("SUMIF(C1:C3,\"apple\",B1:B3)"), n(20.0));
    assert_eq!(eval("COUNTIF(C1:C3,\"<>apple\")"), n(2.0));
    assert_eq!(eval("COUNTIF(A1:A5,2)"), n(1.0));
    assert_eq!(eval("COUNTIF(D1:D1,5)"), n(1.0));
    assert_eq!(eval("COUNTIF(A1:A10,\"\")"), n(5.0));
    assert_eq!(eval("COUNTIF(C1:C4,\"?????\")"), n(1.0));
    assert_eq!(eval("COUNTIF(A1:A5,TRUE)"), n(1.0));
    assert_eq!(eval("AVERAGEIF(A1:A3,\">=2\")"), n(2.5));
    assert_eq!(eval("AVERAGEIF(A1:A3,\">9\")"), e(CellError::Div0));
    assert_eq!(eval("COUNTIFS(A1:A3,\">1\",B1:B3,\"<30\")"), n(1.0));
    assert_eq!(eval("SUMIFS(B1:B3,A1:A3,\">1\",C1:C3,\"c*\")"), n(30.0));
}

#[test]
fn logic() {
    assert_eq!(eval("IF(A1>0,\"pos\",\"neg\")"), t("pos"));
    assert_eq!(eval("IF(A1>5,\"pos\")"), Value::Bool(false));
    assert_eq!(eval("IF(A1,,1)"), n(0.0));
    assert_eq!(eval("IF(\"x\",1,2)"), e(CellError::Value));
    assert_eq!(eval("IF(TRUE,1,1/0)"), n(1.0));
    assert_eq!(eval("IFS(A1>5,\"a\",A1>0,\"b\")"), t("b"));
    assert_eq!(eval("IFS(A1>5,\"a\")"), e(CellError::Na));
    assert_eq!(eval("AND(A1:A3)"), Value::Bool(true));
    assert_eq!(eval("AND(TRUE,0)"), Value::Bool(false));
    assert_eq!(eval("OR(C1:C3)"), e(CellError::Value));
    assert_eq!(eval("XOR(TRUE,TRUE,TRUE)"), Value::Bool(true));
    assert_eq!(eval("NOT(0)"), Value::Bool(true));
    assert_eq!(eval("IFERROR(1/0,\"oops\")"), t("oops"));
    assert_eq!(eval("IFERROR(5,\"oops\")"), n(5.0));
    assert_eq!(eval("IFNA(NA(),0)"), n(0.0));
    assert_eq!(eval("IFNA(1/0,0)"), e(CellError::Div0));
    assert_eq!(eval("TRUE()"), Value::Bool(true));
    assert_eq!(eval("CHOOSE(2,\"a\",\"b\")"), t("b"));
}

#[test]
fn text_functions() {
    assert_eq!(eval("CONCATENATE(\"a\",1,TRUE)"), t("a1TRUE"));
    assert_eq!(eval("CONCAT(A1:A3,\"x\")"), t("123x"));
    assert_eq!(eval("TEXTJOIN(\"-\",TRUE,C1:C4)"), t("banana-Apple-cherry"));
    assert_eq!(eval("LEN(\"中文abc\")"), n(5.0));
    assert_eq!(eval("LEN(123.5)"), n(5.0));
    assert_eq!(eval("LEFT(\"中文abc\",2)"), t("中文"));
    assert_eq!(eval("LEFT(\"abc\")"), t("a"));
    assert_eq!(eval("RIGHT(\"abc\",5)"), t("abc"));
    assert_eq!(eval("LEFT(\"abc\",-1)"), e(CellError::Value));
    assert_eq!(eval("MID(\"abcdef\",2,3)"), t("bcd"));
    assert_eq!(eval("MID(\"abc\",5,2)"), t(""));
    assert_eq!(eval("MID(\"abc\",0,2)"), e(CellError::Value));
    assert_eq!(eval("UPPER(\"abc\")"), t("ABC"));
    assert_eq!(eval("LOWER(\"ÀB\")"), t("àb"));
    assert_eq!(eval("TRIM(\"  a   b  \")"), t("a b"));
    assert_eq!(eval("VALUE(\"1,234.5\")"), n(1234.5));
    assert_eq!(eval("VALUE(\"50%\")"), n(0.5));
    assert_eq!(eval("VALUE(\"abc\")"), e(CellError::Value));
    assert_eq!(eval("FIND(\"b\",\"abcb\")"), n(2.0));
    assert_eq!(eval("FIND(\"B\",\"abcb\")"), e(CellError::Value));
    assert_eq!(eval("FIND(\"b\",\"abcb\",3)"), n(4.0));
    assert_eq!(eval("SEARCH(\"B\",\"abcb\")"), n(2.0));
    assert_eq!(eval("SEARCH(\"c?\",\"abcb\")"), n(3.0));
    assert_eq!(eval("SUBSTITUTE(\"a-b-c\",\"-\",\"+\")"), t("a+b+c"));
    assert_eq!(eval("SUBSTITUTE(\"a-b-c\",\"-\",\"+\",2)"), t("a-b+c"));
    assert_eq!(eval("REPT(\"ab\",3)"), t("ababab"));
    assert_eq!(eval("REPT(\"ab\",-1)"), e(CellError::Value));
    assert_eq!(eval("EXACT(\"a\",\"A\")"), Value::Bool(false));
    assert_eq!(eval("TEXT(1234.5,\"#,##0.00\")"), t("1,234.50"));
    assert_eq!(eval("TEXT(45306,\"yyyy-mm-dd\")"), t("2024-01-15"));
}

#[test]
fn lookups() {
    assert_eq!(eval("VLOOKUP(2,A1:B3,2,FALSE)"), n(20.0));
    assert_eq!(eval("VLOOKUP(2.5,A1:B3,2)"), n(20.0));
    assert_eq!(eval("VLOOKUP(0,A1:B3,2)"), e(CellError::Na));
    assert_eq!(eval("VLOOKUP(9,A1:B3,2,FALSE)"), e(CellError::Na));
    assert_eq!(eval("VLOOKUP(2,A1:B3,3,FALSE)"), e(CellError::Ref));
    assert_eq!(eval("VLOOKUP(2,A1:B3,0,FALSE)"), e(CellError::Value));
    assert_eq!(eval("VLOOKUP(\"APPLE\",C1:C3,1,FALSE)"), t("Apple"));
    assert_eq!(eval("HLOOKUP(10,B1:B3,2,FALSE)"), n(20.0));
    assert_eq!(eval("HLOOKUP(10,B1:B3,4,FALSE)"), e(CellError::Ref));
    assert_eq!(eval("HLOOKUP(1,A1:B2,2,FALSE)"), n(2.0));
    assert_eq!(eval("MATCH(3,A1:A3,0)"), n(3.0));
    assert_eq!(eval("MATCH(25,B1:B4)"), n(2.0));
    assert_eq!(eval("MATCH(\"ch*\",C1:C3,0)"), n(3.0));
    assert_eq!(eval("MATCH(99,A1:A3,0)"), e(CellError::Na));
    assert_eq!(eval("INDEX(B1:B4,3)"), n(30.0));
    assert_eq!(eval("INDEX(A1:B4,2,2)"), n(20.0));
    assert_eq!(eval("INDEX(A1:B4,5,1)"), e(CellError::Ref));
    assert_eq!(eval("SUM(INDEX(A1:B3,0,2))"), n(60.0));
    assert_eq!(eval("INDEX(B1:B4,MATCH(\"cherry\",C1:C4,0))"), n(30.0));
}

#[test]
fn information_and_dates() {
    assert_eq!(eval("ISBLANK(E99)"), Value::Bool(true));
    assert_eq!(eval("ISBLANK(A1)"), Value::Bool(false));
    assert_eq!(eval("ISNUMBER(D1)"), Value::Bool(false));
    assert_eq!(eval("ISTEXT(D1)"), Value::Bool(true));
    assert_eq!(eval("ISERROR(1/0)"), Value::Bool(true));
    assert_eq!(eval("ISNA(NA())"), Value::Bool(true));
    assert_eq!(eval("ISNA(1/0)"), Value::Bool(false));
    assert_eq!(eval("DATE(2024,1,15)"), n(45306.0));
    assert_eq!(eval("DATE(1900,2,29)"), n(60.0));
    assert_eq!(eval("DATE(1900,3,1)"), n(61.0));
    assert_eq!(eval("DATE(2024,13,1)"), n(45658.0));
    assert_eq!(eval("DATE(2024,3,0)"), n(45351.0));
    assert_eq!(eval("DATE(24,1,1)"), eval("DATE(1924,1,1)"));
    assert_eq!(eval("YEAR(45306)"), n(2024.0));
    assert_eq!(eval("MONTH(45306)"), n(1.0));
    assert_eq!(eval("DAY(45306)"), n(15.0));
    assert_eq!(eval("DAY(60)"), n(29.0));
    assert_eq!(eval("YEAR(-1)"), e(CellError::Num));
    assert_eq!(eval("DATE(10000,1,1)"), e(CellError::Num));
}

#[test]
fn circular_references_are_caught() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        tx.set_input(sheet, at("A1"), "=B1+1")?;
        tx.set_input(sheet, at("B1"), "=A1*2")?;
        tx.set_input(sheet, at("C1"), "=C1")?;
        tx.set_input(sheet, at("D1"), "=SUM(D:D)")?;
        tx.set_input(sheet, at("E1"), "=A1+1")?;
        tx.set_input(sheet, at("F1"), "=5")
    })
    .unwrap();
    for place in ["A1", "B1", "C1", "D1", "E1"] {
        assert_eq!(
            wb.value(sheet, at(place)),
            e(CellError::Circular),
            "{place}"
        );
    }
    assert_eq!(wb.value(sheet, at("F1")), n(5.0));
    // Breaking the cycle recalculates.
    wb.edit(Origin::User, |tx| tx.set_input(sheet, at("B1"), "7"))
        .unwrap();
    assert_eq!(wb.value(sheet, at("A1")), n(8.0));
    assert_eq!(wb.value(sheet, at("E1")), n(9.0));
}

#[test]
fn long_chains_do_not_exhaust_the_stack() {
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    // Each cell refers to the one below, so evaluation in order goes deep.
    wb.edit(Origin::User, |tx| {
        for row in 0..3000u32 {
            tx.set_formula(sheet, CellRef::new(row, 0), &format!("A{}+1", row + 2))?;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(wb.value(sheet, CellRef::new(0, 0)), n(3000.0));
}

#[test]
fn references_across_sheets() {
    let mut wb = Workbook::new();
    let first = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        let second = tx.add_sheet(Some("数据 表"), None)?;
        tx.set_input(second, at("A1"), "41")?;
        tx.set_input(first, at("A1"), "='数据 表'!A1+1")
    })
    .unwrap();
    assert_eq!(wb.value(first, at("A1")), n(42.0));
}
