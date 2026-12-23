//! Files made to break a reader, by hand or by accident, are read as far as
//! they make sense or refused. They neither crash nor take forever.

use kernova_sheet::{CellRef, Origin, Value};
use kernova_xlsx::{export, import};
use std::io::{Cursor, Write};
use std::time::{Duration, Instant};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// What a thread of a pool has on macOS. Unoptimized code takes several
/// times as much for a call.
const LITTLE: usize = if cfg!(debug_assertions) { 2048 } else { 512 } * 1024;

/// A file with one sheet: what is in `<sheetData>`, what comes after it,
/// and what comes after the sheets in the workbook.
fn file(data: &str, after: &str, workbook: &str) -> Vec<u8> {
    let types = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let package = "http://schemas.openxmlformats.org/package/2006";
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="{package}/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{types}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{types}.worksheet+xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="{package}/relationships"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="表" sheetId="1" r:id="rId1"/></sheets>{workbook}</workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="{package}/relationships"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(r#"<worksheet xmlns="{MAIN}">{data}{after}</worksheet>"#),
        ),
    ];
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Opens a file and saves it, on a thread with little stack. What B1 holds
/// after, or `None` if the file was refused.
fn opened(what: &str, bytes: Vec<u8>) -> Option<Value> {
    let start = Instant::now();
    eprintln!("{what}");
    let work = move || {
        let imported = import(&bytes).ok()?;
        let mut book = imported.workbook;
        let sheet = book.active();
        let value = book.sheet(sheet)?.cell(CellRef::new(0, 1));
        let value = value.map_or(Value::Empty, |cell| cell.computed().clone());
        // Changed and saved, over the file and as a new one.
        let _ = book.edit(Origin::User, |tx| {
            tx.set_input(sheet, CellRef::new(3, 3), "1")
        });
        let _ = export(&book);
        book.set_source(None);
        let _ = export(&book);
        Some(value)
    };
    let thread = std::thread::Builder::new().stack_size(LITTLE);
    let value = thread.spawn(work).unwrap().join();
    let value = value.unwrap_or_else(|_| panic!("{what} crashed"));
    eprintln!("  {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(20), "{what}");
    value
}

/// A sheet whose B1 has this formula, with 7 as its result.
fn with_formula(formula: &str) -> Vec<u8> {
    let formula = formula.replace('&', "&amp;").replace('<', "&lt;");
    let data = format!(
        r#"<sheetData><row r="1"><c r="A1"><v>1</v></c><c r="B1"><f>{formula}</f><v>7</v></c></row></sheetData>"#
    );
    file(&data, "", "")
}

#[test]
fn formulas() {
    let long = "1+".repeat(4000) + "1";
    assert_eq!(
        opened("a long sum", with_formula(&long)),
        Some(Value::Number(4001.0))
    );
    // Those that make no sense keep what they last gave.
    for (what, formula) in [
        ("far too long", "1+".repeat(400_000) + "1"),
        ("parentheses", "(".repeat(4000) + "1" + &")".repeat(4000)),
        ("only opened", "(".repeat(8000)),
        ("functions", "ABS(".repeat(2000) + "1" + &")".repeat(2000)),
        ("signs", "-".repeat(8000) + "1"),
        ("percent", "1".to_owned() + &"%".repeat(8000)),
        ("spilled", "A1".to_owned() + &"#".repeat(8000)),
        ("called", "SUM(1)".to_owned() + &"(1)".repeat(2000)),
        ("brackets", "[".repeat(8000)),
        ("quotes", "\"".repeat(8001)),
        ("braces", "{".repeat(8000)),
    ] {
        assert_eq!(
            opened(what, with_formula(&formula)),
            Some(Value::Number(7.0)),
            "{what}"
        );
    }
    let endless = "_xlfn.LET(_xlpm.f,_xlfn.LAMBDA(_xlpm.f,_xlpm.f(_xlpm.f)),_xlpm.f(_xlpm.f))";
    assert!(opened("calls itself", with_formula(endless)).is_some());
}

#[test]
fn filters_and_names() {
    let data = r#"<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>名称</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>AAAA</t></is></c></row></sheetData>"#;
    let data = data.replace("AAAA", &"a".repeat(32_767));
    let stars = "a*".repeat(127) + "b";
    let filter = format!(
        r#"<autoFilter ref="A1:A2"><filterColumn colId="0"><customFilters><customFilter val="{stars}"/></customFilters></filterColumn></autoFilter>"#
    );
    assert!(opened("stars", file(&data, &filter, "")).is_some());
    let names: String = (0..5000)
        .map(|i| {
            format!(
                r#"<definedName name="名{i}">名{}+名{}</definedName>"#,
                (i + 1) % 5000,
                (i + 2) % 5000
            )
        })
        .collect();
    let names = format!("<definedNames>{names}</definedNames>");
    let data = r#"<sheetData><row r="1"><c r="B1"><f>名0</f><v>7</v></c></row></sheetData>"#;
    assert!(opened("names of names", file(data, "", &names)).is_some());
    let names = r#"<definedNames><definedName name="名0">名1</definedName><definedName name="名1">名0</definedName></definedNames>"#;
    assert!(opened("names in a circle", file(data, "", names)).is_some());
}

#[test]
fn places_beyond_the_sheet() {
    let row = |r: &str, c: &str| {
        format!(r#"<sheetData><row r="{r}"><c r="{c}"><v>1</v></c></row></sheetData>"#)
    };
    for (r, c) in [
        ("0", "A0"),
        ("4294967296", "A4294967296"),
        ("-1", "A-1"),
        ("1", "ZZZZZZZZZ1"),
        ("99999999999999999999999", "XFE1"),
        ("", ""),
    ] {
        opened("a cell nowhere", file(&row(r, c), "", ""));
    }
    let data = row("1", "A1");
    for after in [
        r#"<mergeCells><mergeCell ref="A1:XFD1048576"/><mergeCell ref="B2:C3"/><mergeCell ref="A:A"/></mergeCells>"#,
        r#"<autoFilter ref="A1:XFD1048576"/>"#,
        r#"<autoFilter ref="Z9:A1"><filterColumn colId="4294967295"><filters><filter val="1"/></filters></filterColumn></autoFilter>"#,
    ] {
        opened(after, file(&data, after, ""));
    }
    let columns = r#"<cols><col min="1" max="4294967295" width="1e308" customWidth="1"/><col min="9" max="2" width="NaN"/></cols>"#;
    opened("columns", file(&format!("{columns}{data}"), "", ""));
    let all = r#"<sheetData><row r="1"><c r="B1"><f t="shared" ref="A1:XFD1048576" si="0">A1+1</f><v>7</v></c><c r="C1"><f t="array" ref="C1:XFD1048576">A1:A2</f></c></row></sheetData>"#;
    opened("formulas over everything", file(all, "", ""));
}

#[test]
fn elements_in_elements() {
    let deep = "<a>".repeat(200_000) + &"</a>".repeat(200_000);
    opened(
        "elements",
        file("<sheetData/>", &format!("<extLst>{deep}</extLst>"), ""),
    );
}
