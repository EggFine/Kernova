//! Formulas that work with arrays, in files: those that spill, those
//! entered with Ctrl+Shift+Enter, and ordinary ones, which take one value
//! where a range stands for one.

use kernova_ooxml::xml::{Element, parse};
use kernova_sheet::{
    Calculation, CellRange, CellRef, EditError, Extent, Origin, SheetId, Tx, Value, Workbook,
};
use kernova_xlsx::{FileKind, export, export_as, import};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

const SHEET: &str = "xl/worksheets/sheet1.xml";
const METADATA: &str = r#"<metadata xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:xda="http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray"><metadataTypes count="2"><metadataType name="XLRICHVALUE" minSupportedVersion="120000"/><metadataType name="XLDAPR" minSupportedVersion="120000" cellMeta="1"/></metadataTypes><futureMetadata name="XLDAPR" count="1"><bk><extLst><ext uri="{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}"><xda:dynamicArrayProperties fDynamic="1" fCollapsed="0"/></ext></extLst></bk></futureMetadata><cellMetadata count="2"><bk><rc t="1" v="0"/></bk><bk><rc t="2" v="0"/></bk></cellMetadata></metadata>"#;

/// Column A holds 3, 1, 2; the rest is what each test puts there.
const NUMBERS: &str = r#"<row r="1"><c r="A1"><v>3</v></c>{1}</row><row r="2"><c r="A2"><v>1</v></c>{2}</row><row r="3"><c r="A3"><v>2</v></c>{3}</row>"#;

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

fn over(text: &str) -> CellRange {
    text.parse().unwrap()
}

/// A file with one sheet, whose three rows hold `rows` after the numbers,
/// and with the metadata part or not.
fn file(rows: [&str; 3], metadata: bool, calculation: &str) -> Vec<u8> {
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let types = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let mut data = NUMBERS.to_owned();
    for (i, row) in rows.iter().enumerate() {
        data = data.replace(&format!("{{{}}}", i + 1), row);
    }
    let mut parts = vec![
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{types}.sheet.main+xml"/><Override PartName="/{SHEET}" ContentType="{types}.worksheet+xml"/><Override PartName="/xl/metadata.xml" ContentType="{types}.sheetMetadata+xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                r#"<workbook xmlns="{main}" xmlns:r="{rel}"><sheets><sheet name="表" sheetId="1" r:id="rId1"/></sheets><definedNames><definedName name="数">表!$A$1:$A$3</definedName></definedNames>{calculation}</workbook>"#
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{rel}/worksheet" Target="worksheets/sheet1.xml"/>{}</Relationships>"#,
                if metadata {
                    format!(
                        r#"<Relationship Id="rId2" Type="{rel}/sheetMetadata" Target="metadata.xml"/>"#
                    )
                } else {
                    String::new()
                }
            ),
        ),
        (
            SHEET,
            format!(
                r#"<worksheet xmlns="{main}"><dimension ref="A1:H9"/><sheetData>{data}</sheetData></worksheet>"#
            ),
        ),
    ];
    if metadata {
        parts.push(("xl/metadata.xml", METADATA.to_owned()));
    } else {
        parts[0].1 = parts[0].1.replace(
            &format!(
                r#"<Override PartName="/xl/metadata.xml" ContentType="{types}.sheetMetadata+xml"/>"#
            ),
            "",
        );
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(name, options).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

struct Book(Workbook, SheetId);

impl Book {
    fn open(source: &[u8]) -> Self {
        let read = import(source).unwrap();
        assert!(read.warnings.is_empty(), "{:?}", read.warnings);
        let sheet = read.workbook.active();
        Book(read.workbook, sheet)
    }

    fn edit(&mut self, f: impl FnOnce(&mut Tx<'_>, SheetId) -> Result<(), EditError>) {
        let sheet = self.1;
        self.0.edit(Origin::User, |tx| f(tx, sheet)).unwrap();
    }

    fn put(&mut self, place: &str, text: &str) {
        self.edit(|tx, sheet| tx.set_input(sheet, at(place), text));
    }

    fn text(&self, place: &str) -> &str {
        let cell = self.0.sheet(self.1).unwrap().cell(at(place));
        cell.and_then(|cell| cell.formula_text())
            .unwrap_or_default()
    }

    fn fills(&self, place: &str) -> Option<Extent> {
        self.0.sheet(self.1).unwrap().cell(at(place))?.fills()
    }

    fn shown(&self, range: &str) -> String {
        shown(&self.0, self.1, over(range))
    }

    /// Saves into the file it came from, and reads what was written.
    fn save(&self) -> Saved {
        Saved::of(&export_as(&self.0, FileKind::Workbook).unwrap().bytes)
    }
}

fn shown(book: &Workbook, sheet: SheetId, range: CellRange) -> String {
    let row = |row| {
        let cols = range.start.col..=range.end.col;
        let texts = cols.map(|col| book.display(sheet, CellRef::new(row, col)));
        texts.collect::<Vec<_>>().join(",")
    };
    let rows: Vec<String> = (range.start.row..=range.end.row).map(row).collect();
    rows.join(";")
}

/// The first sheet of a file, cell by cell.
struct Saved {
    bytes: Vec<u8>,
    parts: BTreeMap<String, String>,
    cells: BTreeMap<String, Element>,
}

impl Saved {
    fn of(bytes: &[u8]) -> Saved {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut parts = BTreeMap::new();
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).unwrap();
            let mut text = String::new();
            file.read_to_string(&mut text).unwrap();
            parts.insert(file.name().unwrap().into_owned(), text);
        }
        let sheet = parse(parts[SHEET].as_bytes()).unwrap();
        let rows = sheet
            .child("x:sheetData")
            .unwrap()
            .children_named("x:row")
            .cloned()
            .collect::<Vec<_>>();
        let cells = rows.iter().flat_map(|row| row.children_named("x:c"));
        let cells = cells.map(|c| (c.attr("r").unwrap().to_owned(), c.clone()));
        Saved {
            bytes: bytes.to_vec(),
            cells: cells.collect(),
            parts,
        }
    }

    /// A cell's `cm`, its formula with its kind and range, and its value.
    fn cell(&self, place: &str) -> String {
        let Some(cell) = self.cells.get(place) else {
            return "-".into();
        };
        let mut out = Vec::new();
        if let Some(mark) = cell.attr("cm") {
            out.push(format!("cm{mark}"));
        }
        if let Some(formula) = cell.child("x:f") {
            if let Some(kind) = formula.attr("t") {
                let range = formula.attr("ref").unwrap_or("?");
                out.push(format!("{kind}({range})"));
            }
            out.push(format!("={}", formula.text()));
        }
        if let Some(value) = cell.child("x:v") {
            out.push(value.text());
        }
        out.join(" ")
    }

    fn cells(&self, places: &str) -> Vec<String> {
        places.split(' ').map(|place| self.cell(place)).collect()
    }

    /// Whether every value a workbook shows is in the file, and no other.
    fn says(&self, book: &Workbook, sheet: SheetId, what: &str) {
        let strings = self.parts.get("xl/sharedStrings.xml").map(|part| {
            let list = parse(part.as_bytes()).unwrap();
            let texts = list.children_named("x:si").map(|si| si.child("x:t"));
            let texts = texts.map(|t| t.map_or(String::new(), Element::text));
            texts.collect::<Vec<_>>()
        });
        let mut there: BTreeMap<String, String> = BTreeMap::new();
        for (place, cell) in &self.cells {
            if let Some(value) = cell.child("x:v") {
                let mut value = value.text();
                if cell.attr("t") == Some("s") {
                    value = strings.as_ref().unwrap()[value.parse::<usize>().unwrap()].clone();
                }
                there.insert(place.clone(), value);
            }
        }
        let shown = book.filled(sheet).collect::<Vec<_>>().into_iter();
        let shown = shown.filter_map(|(at, value)| {
            let value = match &*value {
                Value::Number(n) => n.to_string(),
                Value::Text(text) => text.clone(),
                Value::Bool(b) => if *b { "1" } else { "0" }.to_owned(),
                // Files have no word for a circle.
                Value::Error(error) if error.as_str() == "#CIRC!" => {
                    there.remove(&at.to_string());
                    return None;
                }
                Value::Error(error) => error.as_str().to_owned(),
                Value::Empty => return None,
            };
            Some((at.to_string(), value))
        });
        let shown: BTreeMap<String, String> = shown.collect();
        assert_eq!(there, shown, "{what}");
    }
}

const SORTED: [&str; 3] = [
    r#"<c r="C1" cm="2"><f t="array" ref="C1:C3">_xlfn._xlws.SORT(A1:A3)</f><v>1</v></c>"#,
    r#"<c r="C2"><v>2</v></c>"#,
    r#"<c r="C3"><v>3</v></c>"#,
];

#[test]
fn what_a_formula_spills_is_not_typed_in() {
    let mut book = Book::open(&file(SORTED, true, ""));
    assert_eq!(book.text("C1"), "SORT(A1:A3)");
    assert_eq!(book.fills("C1"), None);
    assert_eq!(book.shown("C1:C3"), "1;2;3");
    let sheet = book.0.sheet(book.1).unwrap();
    assert!(sheet.cell(at("C2")).is_none());
    // Nor is it in the way of what the formula gives now.
    book.put("A2", "9");
    assert_eq!(book.shown("C1:C3"), "2;3;9");
}

#[test]
fn a_formula_entered_with_ctrl_shift_enter_keeps_its_cells() {
    let rows = [
        r#"<c r="C1"><f t="array" ref="C1:C2">A1:A3*2</f><v>6</v></c><c r="E1"><f t="array" ref="E1">SUM(A1:A3*A1:A3)</f><v>14</v></c>"#,
        r#"<c r="C2"><v>2</v></c>"#,
        "",
    ];
    // Without a mark, whether or not the file has any.
    for metadata in [true, false] {
        let book = Book::open(&file(rows, metadata, ""));
        assert_eq!(book.text("C1"), "A1:A3*2");
        assert_eq!(book.fills("C1"), Some(Extent::of(over("C1:C2"))));
        assert_eq!(book.shown("C1:C3"), "6;2;");
        assert_eq!(book.shown("E1:E2"), "14;");
    }
}

#[test]
fn an_ordinary_formula_takes_one_value() {
    let rows = [
        r#"<c r="C1"><f>A1:A3*2</f><v>6</v></c><c r="D1"><f>SUMPRODUCT(A1:A3*A1:A3)</f><v>14</v></c>"#,
        r#"<c r="C2"><f>数+1</f><v>2</v></c><c r="D2"><f>_xlfn.UNIQUE(A1:A3)</f><v>3</v></c>"#,
        r#"<c r="C3"><f>SUM(数)</f><v>6</v></c>"#,
    ];
    let mut book = Book::open(&file(rows, false, ""));
    let texts = ["C1", "D1", "C2", "D2", "C3"].map(|place| book.text(place).to_owned());
    let known = [
        "@A1:A3*2",
        "SUMPRODUCT(A1:A3*A1:A3)",
        "@数+1",
        "@UNIQUE(A1:A3)",
        "SUM(数)",
    ];
    assert_eq!(texts, known);
    assert_eq!(book.shown("C1:D3"), "6,14;2,3;6,");
    // They go back as they were, with other values.
    book.put("A2", "5");
    let saved = book.save();
    assert_eq!(
        saved.cells("C1 D1 C2 D2 C3"),
        [
            "=A1:A3*2 6",
            "=SUMPRODUCT(A1:A3*A1:A3) 38",
            "=数+1 6",
            "=_xlfn.UNIQUE(A1:A3) 3",
            "=SUM(数) 10",
        ]
    );
    assert!(!saved.parts.contains_key("xl/metadata.xml"));
}

#[test]
fn a_formula_that_spills_follows_its_values() {
    let source = file(SORTED, true, "");
    let mut book = Book::open(&source);
    // Something else changes: it stays as the file has it.
    book.put("E1", "x");
    let saved = book.save();
    for row in SORTED {
        assert!(saved.parts[SHEET].contains(row), "{row}");
    }
    // Other values.
    book.put("A2", "9");
    let saved = book.save();
    let sorted = "cm2 array(C1:C3) =_xlfn._xlws.SORT(A1:A3)";
    assert_eq!(
        saved.cells("C1 C2 C3"),
        [&format!("{sorted} 2"), "3", "9"].map(String::from)
    );
    // Another formula, for fewer cells and for more.
    book.put("C1", "=SORT(A1:A2)");
    let saved = book.save();
    let sorted = "cm2 array(C1:C2) =_xlfn._xlws.SORT(A1:A2) 3";
    assert_eq!(saved.cells("C1 C2 C3"), [sorted, "9", "-"]);
    book.put("C1", "=SEQUENCE(4,2)");
    let saved = book.save();
    assert_eq!(
        saved.cells("C1 D1 C3 D4 C5"),
        [
            "cm2 array(C1:D4) =_xlfn.SEQUENCE(4,2) 1",
            "2",
            "5",
            "8",
            "-"
        ]
    );
    assert_eq!(saved.parts["xl/metadata.xml"], METADATA);
    saved.says(&book.0, book.1, "SEQUENCE");
    // Without it nothing is left of it.
    book.edit(|tx, sheet| tx.clear(sheet, over("C1")));
    let saved = book.save();
    assert_eq!(saved.cells("C1 C2 C3 D1"), ["-"; 4]);
}

#[test]
fn one_without_room_says_so() {
    let mut book = Book::open(&file(SORTED, true, ""));
    book.put("C2", "占着");
    let saved = book.save();
    let blocked = "cm2 array(C1) =_xlfn._xlws.SORT(A1:A3) #SPILL!";
    assert_eq!(saved.cells("C1 C2 C3"), [blocked, "0", "-"]);
    // An array of the old kind has no word for it in Excel.
    let rows = [
        r#"<c r="C1"><f t="array" ref="C1:C2">A1:A3*2</f><v>6</v></c>"#,
        r#"<c r="C2"><v>2</v></c>"#,
        "",
    ];
    let mut book = Book::open(&file(rows, false, ""));
    book.put("C2", "7");
    let saved = book.save();
    assert_eq!(
        saved.cells("C1 C2"),
        ["cm1 array(C1) =A1:A3*2 #SPILL!", "7"]
    );
    assert!(saved.parts["[Content_Types].xml"].contains("/xl/metadata.xml"));
}

#[test]
fn arrays_go_along_with_rows_and_cuts() {
    let rows = [
        r#"<c r="C1"><f t="array" ref="C1:C2">A1:A3*2</f><v>6</v></c><c r="E1" cm="2"><f t="array" ref="E1:E3">_xlfn._xlws.SORT(A1:A3)</f><v>1</v></c>"#,
        r#"<c r="C2"><v>2</v></c><c r="E2"><v>2</v></c>"#,
        r#"<c r="E3"><v>3</v></c>"#,
    ];
    let mut book = Book::open(&file(rows, true, ""));
    book.edit(|tx, sheet| tx.insert_rows(sheet, 0, 2));
    book.edit(|tx, sheet| tx.move_range(sheet, over("E3:E5"), sheet, at("G1")));
    let saved = book.save();
    assert_eq!(
        saved.cells("C3 C4 C5 G1 G2 G3 E3 E4"),
        [
            "array(C3:C4) =A3:A5*2 6",
            "2",
            "-",
            "cm2 array(G1:G3) =_xlfn._xlws.SORT(A3:A5) 1",
            "2",
            "3",
            "-",
            "-",
        ]
    );
    saved.says(&book.0, book.1, "moved");
    // A row put into the middle of what they fill.
    book.edit(|tx, sheet| tx.insert_rows(sheet, 3, 1));
    let saved = book.save();
    assert_eq!(book.shown("C3:C6"), "6;0;;");
    assert_eq!(saved.cell("C3"), "array(C3:C4) =A3:A6*2 6");
    saved.says(&book.0, book.1, "in the middle");
}

#[test]
fn new_files_have_marks_too() {
    let mut book = Workbook::new();
    let sheet = book.active();
    book.edit(Origin::User, |tx| {
        for (place, text) in [("A1", "3"), ("A2", "甲"), ("A3", "TRUE"), ("G9", "=1")] {
            tx.set_input(sheet, at(place), text)?;
        }
        tx.set_input(sheet, at("C1"), "=SORT(A1:A3)")?;
        tx.set_input(sheet, at("D1"), "=@A1:A3")?;
        tx.set_array_formula(sheet, over("E1:F2"), "A1:A3")
    })
    .unwrap();
    let saved = Saved::of(&export(&book).unwrap());
    assert_eq!(
        saved.cells("C1 C2 C3 D1 E1 F2 G9"),
        [
            "cm1 array(C1:C3) =_xlfn._xlws.SORT(A1:A3) 3",
            "甲",
            "1",
            "=A1:A3 3",
            "array(E1:F2) =A1:A3 3",
            "甲",
            "=1 1",
        ]
    );
    saved.says(&book, sheet, "new");
    let back = import(&saved.bytes).unwrap();
    assert_eq!(back.warnings, Vec::<String>::new());
    let there = back.workbook.active();
    for (now, read) in [("C1:F3", "C1:F3"), ("G9", "G9")] {
        assert_eq!(
            shown(&book, sheet, over(now)),
            shown(&back.workbook, there, over(read))
        );
    }
    let cells = |book: &Workbook, id| {
        let cells = book.sheet(id).unwrap().cells();
        cells
            .map(|(at, cell)| (at, cell.content.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(cells(&book, sheet), cells(&back.workbook, there));
    // A workbook without arrays has no need of them.
    book.edit(Origin::User, |tx| tx.clear_contents(sheet, over("C1:C1")))
        .unwrap();
    let saved = Saved::of(&export(&book).unwrap());
    assert!(!saved.parts.contains_key("xl/metadata.xml"));
}

#[test]
fn a_name_for_more_cells_makes_a_formula_spill() {
    let rows = [r#"<c r="C1"><f>数*2</f><v>6</v></c>"#, "", ""];
    let mut book = Book::open(&file(rows, false, ""));
    book.edit(|tx, sheet| tx.define_name("数", Some("表!$A$1"), sheet));
    assert_eq!(
        book.save().cell("C1"),
        "cm1 array(C1) =_xlfn.SINGLE(数)*2 6"
    );
    let rows = [r#"<c r="C1"><f>一*2</f><v>6</v></c>"#, "", ""];
    let source = file(rows, false, "");
    let mut parts = Saved::of(&source).parts;
    let names = r#"<definedName name="一">表!$A$1</definedName><definedName name="数">"#;
    let part = parts.get_mut("xl/workbook.xml").unwrap();
    *part = part.replace(r#"<definedName name="数">"#, names);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(name, options).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    let mut book = Book::open(&zip.finish().unwrap().into_inner());
    assert_eq!(book.shown("C1:C2"), "6;");
    book.edit(|tx, sheet| tx.define_name("一", Some("表!$A$1:$A$2"), sheet));
    assert_eq!(book.shown("C1:C2"), "6;2");
    assert_eq!(
        book.save().cells("C1 C2"),
        ["cm1 array(C1:C2) =一*2 6", "2"]
    );
}

#[test]
fn how_a_workbook_is_calculated_is_kept() {
    let calculation = r#"<calcPr calcId="191029" calcMode="manual" iterate="1" iterateCount="7" iterateDelta="0.5" calcOnSave="0"/>"#;
    let mut book = Book::open(&file(["", "", ""], false, calculation));
    let options = Calculation {
        manual: true,
        before_saving: false,
        iterate: true,
        iterations: 7,
        least_change: 0.5,
        ..Calculation::default()
    };
    assert_eq!(book.0.calculation(), options);
    book.put("A1", "4");
    assert!(book.save().parts["xl/workbook.xml"].contains(calculation));
    book.0.set_calculation(Calculation {
        iterate: false,
        ..Calculation::default()
    });
    let saved = book.save();
    let part = &saved.parts["xl/workbook.xml"];
    assert!(
        part.contains(r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#),
        "{part}"
    );
    // And into a file that never said.
    let mut book = Book::open(&file(["", "", ""], false, ""));
    book.0.set_calculation(options);
    let read = import(&book.save().bytes).unwrap().workbook;
    assert_eq!(read.calculation(), options);
    let read = import(&export(&book.0).unwrap()).unwrap().workbook;
    assert_eq!(read.calculation(), options);
}

/// A formula cell of an old file, with the value Excel had for it.
fn old(place: &str, formula: &str, value: &str) -> String {
    format!(r#"<c r="{place}"><f>{formula}</f><v>{value}</v></c>"#)
}

#[test]
fn a_formula_nobody_marked_takes_one_value() {
    // Functions that give several values where no rule expects them to.
    for (text, value) in [
        ("CELL(\"width\",A1)", "10"),
        ("N(OFFSET(A1,{0,1},0))", "3"),
        ("SUBTOTAL(9,OFFSET(A1,{0,1},0))", "3"),
        ("AGGREGATE(14,6,A1:A3,{1,2})", "3"),
        (
            "_xlfn.FILTERXML(\"&lt;a&gt;&lt;b&gt;5&lt;/b&gt;&lt;b&gt;6&lt;/b&gt;&lt;/a&gt;\",\"//b\")",
            "5",
        ),
    ] {
        let rows = [&*old("C1", text, value), &old("C2", "C1*2", "0"), ""];
        for calculation in ["", r#"<calcPr calcMode="manual"/>"#] {
            let mut book = Book::open(&file(rows, false, calculation));
            let shown = book.shown("C1:D1");
            assert!(shown.ends_with(','), "{text}: {shown}");
            assert!(book.text("C1").starts_with('@'), "{text}");
            // Anything else changes, and the file holds it as it did.
            book.put("A3", "9");
            let saved = book.save();
            let there = saved.cells["C1"].child("x:f").unwrap().text();
            let text = text.replace("&lt;", "<").replace("&gt;", ">");
            assert_eq!(there, text);
            assert_eq!(saved.cell("D1"), "-", "{text}");
            assert!(!saved.cell("C1").contains("cm"), "{text}");
            // Also where it has to be written again.
            book.edit(|tx, sheet| tx.insert_rows(sheet, 8, 1));
            book.edit(|tx, sheet| tx.insert_columns(sheet, 1, 1));
            let saved = book.save();
            assert!(!saved.cell("D1").contains("cm"), "{text}");
            let back = Book::open(&saved.bytes);
            assert_eq!(back.text("D1"), book.text("D1"));
        }
    }
    // One that is typed in here gives both, and is marked.
    let mut book = Book::open(&file(["", "", ""], false, ""));
    book.put("C1", "=N(OFFSET(A1,{0,1},0))");
    assert_eq!(book.shown("C1:D1"), "3,1");
    let saved = book.save();
    let there = saved.cell("C1");
    assert_eq!(there, "cm1 array(C1:D1) =N(OFFSET(A1,{0,1},0)) 3");
    assert_eq!(Book::open(&saved.bytes).shown("C1:D1"), "3,1");
}

#[test]
fn by_hand_a_file_shows_what_it_has() {
    // Nothing in it is what calculating would give.
    let rows = [
        &*(old("C1", "A1*2", "70")
            + r#"<c r="E1" cm="2"><f t="array" ref="E1:E2">_xlfn._xlws.SORT(A1:A2)</f><v>80</v></c>"#),
        r#"<c r="C2"><f>A2*2</f></c><c r="E2"><v>81</v></c>"#,
        &old("C3", "RAND()", "0.5"),
    ];
    let by_hand = r#"<calcPr calcId="191029" calcMode="manual"/>"#;
    let source = file(rows, true, by_hand);
    let mut book = Book::open(&source);
    // A formula that has no value yet gets one.
    assert_eq!(book.shown("C1:C3"), "70;2;0.5");
    assert_eq!(book.shown("E1:E2"), "80;81");
    assert!(book.0.is_stale());
    assert_eq!(book.save().bytes, source);
    book.put("A1", "5");
    assert_eq!(book.shown("C1:C3"), "70;2;0.5");
    let file = export_as(&book.0, FileKind::Workbook).unwrap();
    assert_eq!(file.unsettled, []);
    let saved = Saved::of(&file.bytes);
    assert_eq!(
        saved.cells("A1 C1 C2 C3 E2"),
        ["5", "=A1*2 70", "=A2*2", "=RAND() 0.5", "81"]
    );
    assert!(saved.parts["xl/workbook.xml"].contains(by_hand));
    let back = Book::open(&saved.bytes);
    assert_eq!(back.shown("C1:E3"), book.shown("C1:E3"));
    book.0.calculate();
    assert_eq!(book.shown("C1:C2"), "10;2");
    assert_eq!(book.shown("E1:E2"), "1;5");
    assert_eq!(
        book.save().cells("C1 E1"),
        ["=A1*2 10", "cm2 array(E1:E2) =_xlfn._xlws.SORT(A1:A2) 1"]
    );
    // One that asks for it is calculated when it is opened, and goes on
    // asking.
    let asks = r#"<calcPr calcMode="manual" fullCalcOnLoad="1"/>"#;
    let mut book = Book::open(&crate::file(rows, true, asks));
    assert_eq!(book.shown("C1:C2"), "6;2");
    assert!(!book.0.is_stale());
    book.put("A1", "5");
    assert_eq!(book.shown("C1:C2"), "6;2");
    assert!(book.save().parts["xl/workbook.xml"].contains(asks));
}

#[test]
fn values_that_never_settle_do_not_keep_a_file_from_being_saved() {
    let iterate = r#"<calcPr iterate="1"/>"#;
    for (one, other) in [
        ("0.1*(A2+C2)", "0.1*(A3+C1)"),
        // It grows every time.
        ("C2*2+1", "C1*2+1"),
    ] {
        let rows = [
            &*old("C1", one, "1"),
            &old("C2", other, "1"),
            &old("C3", "C2+1", "2"),
        ];
        let mut book = Book::open(&file(rows, false, iterate));
        for i in 0..5 {
            book.put("A2", &(i + 5).to_string());
            let file = export_as(&book.0, FileKind::Workbook).unwrap();
            assert_eq!(file.unsettled, []);
            let back = Book::open(&file.bytes);
            assert_eq!(back.text("C1"), one);
        }
    }
    let rows = [
        &*old("C1", "RAND()", "0.1"),
        &old("C2", "C1+NOW()", "1"),
        &old("C3", "A1*2", "6"),
    ];
    let mut book = Book::open(&file(rows, false, ""));
    book.put("A1", "4");
    let file = export_as(&book.0, FileKind::Workbook).unwrap();
    assert_eq!(file.unsettled, []);
}

#[test]
fn what_a_file_says_of_calculating_stays_unless_it_is_changed() {
    let tables = r#"<calcPr calcId="162913" calcMode="autoNoTable" fullCalcOnLoad="1"/>"#;
    let mut book = Book::open(&file(["", "", ""], false, tables));
    book.put("A1", "4");
    assert!(book.save().parts["xl/workbook.xml"].contains(tables));
    book.0.set_calculation(Calculation {
        iterate: true,
        ..book.0.calculation()
    });
    let saved = book.save();
    let part = &saved.parts["xl/workbook.xml"];
    assert!(part.contains(r#"calcMode="autoNoTable""#), "{part}");
    assert!(part.contains(r#"iterate="1""#), "{part}");
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % u64::from(sides)) as u32
    }
}

#[test]
fn whatever_is_edited_the_file_shows_the_same() {
    let rows = [
        r#"<c r="C1"><f t="array" ref="C1:D2">A1:A3*2</f><v>6</v></c><c r="D1"><v>6</v></c><c r="F1" cm="2"><f t="array" ref="F1:F3">_xlfn._xlws.SORT(A1:A3)</f><v>1</v></c><c r="H1"><f>A1:A3</f><v>3</v></c>"#,
        r#"<c r="C2"><v>2</v></c><c r="D2"><v>2</v></c><c r="F2"><v>2</v></c>"#,
        r#"<c r="F3"><v>3</v></c>"#,
    ];
    let source = file(rows, true, "");
    // As many as `KERNOVA_SEEDS` says, from `KERNOVA_FIRST_SEED` on.
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let first = number("KERNOVA_FIRST_SEED").unwrap_or(1);
    for seed in first..first + number("KERNOVA_SEEDS").unwrap_or(15) {
        let mut dice = Dice(seed * 7_919);
        let mut book = Book::open(&source);
        let mut done = Vec::new();
        for _ in 0..12 {
            let place = CellRef::new(dice.roll(7), dice.roll(8));
            let end = CellRef::new(place.row + dice.roll(3), place.col + dice.roll(3));
            let range = CellRange::new(place, end);
            let sheet = book.1;
            let formulas = [
                "SORT(A1:A3)",
                "A1:B2&\"x\"",
                "SEQUENCE(2,3)",
                "@A1:A5",
                "SUM(A1:C3)",
                "F1#",
                "IF(A1:A4>1,A1:A4,\"\")",
                "数*2",
            ];
            let text = formulas[dice.roll(formulas.len() as u32) as usize];
            let kind = dice.roll(9);
            done.push(format!("{kind} {range} {text}"));
            let result = book.0.edit(Origin::User, |tx| match kind {
                0 => tx.insert_rows(sheet, place.row, 1),
                1 => tx.delete_rows(sheet, place.row, 1),
                2 => tx.move_range(sheet, range, sheet, CellRef::new(end.col, end.row)),
                3 => tx.clear_contents(sheet, range),
                4 | 5 => tx.set_input(sheet, place, &format!("={text}")),
                6 | 7 => tx.set_array_formula(sheet, range, text),
                _ => tx.set_input(sheet, place, &place.row.to_string()),
            });
            if result.is_err() {
                continue;
            }
            let what = format!("{seed}: {done:#?}");
            let saved = export_as(&book.0, FileKind::Workbook);
            let saved = Saved::of(
                &saved
                    .unwrap_or_else(|error| panic!("{what}: {error:?}"))
                    .bytes,
            );
            saved.says(&book.0, sheet, &what);
            let new = Saved::of(&export(&book.0).unwrap());
            new.says(&book.0, sheet, &what);
        }
    }
}

#[test]
fn libreoffice_agrees() {
    let is_there = std::process::Command::new("soffice")
        .arg("--version")
        .output();
    if is_there.is_err() {
        eprintln!("soffice is not installed; skipped");
        return;
    }
    let mut book = Workbook::new();
    let sheet = book.active();
    book.edit(Origin::User, |tx| {
        for (place, text) in [
            ("A1", "3"),
            ("A2", "1"),
            ("A3", "2"),
            ("C1", "=A1:A3*2"),
            ("G1", "=SUM(A1:A3*A1:A3)"),
            ("G2", "=@A1:A3"),
        ] {
            tx.set_input(sheet, at(place), text)?;
        }
        tx.set_array_formula(sheet, over("D1:E2"), "A1:A3+1")
    })
    .unwrap();
    let dir = std::env::temp_dir().join(format!("kernova-arrays-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("back")).unwrap();
    let path = dir.join("arrays.xlsx");
    std::fs::write(&path, export(&book).unwrap()).unwrap();
    let run = std::process::Command::new("soffice")
        .args(["--headless", "--convert-to", "xlsx", "--outdir"])
        .arg(dir.join("back"))
        .arg(&path)
        .env("HOME", &dir)
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let back = import(&std::fs::read(dir.join("back/arrays.xlsx")).unwrap()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let there = back.workbook.active();
    let all = over("A1:G4");
    let ours = shown(&book, sheet, all);
    assert_eq!(ours, "3,,6,4,4,,14;1,,2,2,2,,1;2,,4,,,,;,,,,,,");
    assert_eq!(shown(&back.workbook, there, all), ours);
    // It writes every array formula as one that fills set cells.
    let filled = back.workbook.array_at(there, at("E2"));
    assert_eq!(filled, Some(over("D1:E2")));
}
