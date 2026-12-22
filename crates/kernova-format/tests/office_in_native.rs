//! What an Excel file holds besides the workbook survives a stay in a
//! `.kns` file.

use kernova_format::native::{export_workbook, export_workbook_copy, import_workbook};
use kernova_format::workbook::{WorkbookFormat, export, import};
use kernova_ooxml::xml::parse;
use kernova_sheet::{CellRange, CellRef, Origin, Tx, Workbook};
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;

fn pack(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn unpack(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..zip.len())
        .map(|index| {
            let mut file = zip.by_index(index).unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            (file.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

/// The workbook with a bit of everything that `kernova-xlsx` tests with.
fn rich() -> Vec<u8> {
    let text = include_str!("../../kernova-xlsx/tests/fixtures/rich.txt").replace("\r\n", "\n");
    let parts: Vec<(String, Vec<u8>)> = format!("\n{text}")
        .split("\n### ")
        .skip(1)
        .map(|section| {
            let (name, body) = section.split_once('\n').unwrap();
            (name.to_owned(), body.trim_end().as_bytes().to_vec())
        })
        .collect();
    pack(&parts)
}

fn open(bytes: &[u8]) -> Workbook {
    import(WorkbookFormat::Xlsx, bytes, "").unwrap().workbook
}

fn xlsx(workbook: &Workbook) -> Vec<u8> {
    export(WorkbookFormat::Xlsx, workbook).unwrap()
}

fn edit(workbook: &mut Workbook, f: impl FnOnce(&mut Tx) -> Result<(), kernova_sheet::EditError>) {
    workbook.edit(Origin::User, f).unwrap();
}

fn area(text: &str) -> CellRange {
    text.parse().unwrap()
}

#[test]
fn an_excel_file_comes_out_of_a_kns_as_it_went_in() {
    let source = rich();
    let again = import_workbook(&export_workbook(&open(&source)).unwrap()).unwrap();
    assert_eq!(xlsx(&again), source);
    // And a second time.
    let again = import_workbook(&export_workbook(&again).unwrap()).unwrap();
    assert_eq!(xlsx(&again), source);
}

#[test]
fn edits_before_and_after_the_stay_add_up() {
    let mut workbook = open(&rich());
    let sheet = workbook.sheets()[0].id();
    let other = workbook.sheets()[3].id();
    edit(&mut workbook, |tx| {
        tx.insert_rows(sheet, 1, 2)?;
        tx.move_range(sheet, area("B4:C5"), other, "D4".parse().unwrap())?;
        tx.update_style(sheet, area("F1:F7"), |style| style.bold = true)
    });
    let direct = xlsx(&workbook);
    let mut again = import_workbook(&export_workbook(&workbook).unwrap()).unwrap();
    for (now, was) in unpack(&xlsx(&again)).iter().zip(unpack(&direct)) {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        assert_eq!((&now.0, text(&now.1)), (&was.0, text(&was.1)));
    }
    // The same edit gives the same file in both.
    let mut wbs = [workbook, again.clone()];
    for workbook in &mut wbs {
        edit(workbook, |tx| {
            tx.delete_rows(sheet, 0, 1)?;
            tx.update_style(sheet, area("F2:F6"), |style| style.italic = true)
        });
    }
    let [a, b] = wbs.map(|workbook| open(&xlsx(&workbook)));
    for (a_sheet, b_sheet) in a.sheets().iter().zip(b.sheets()) {
        assert_eq!(a_sheet.props(), b_sheet.props());
        assert_eq!(a_sheet.cell_count(), b_sheet.cell_count());
        for ((at, a_cell), (_, b_cell)) in a_sheet.cells().zip(b_sheet.cells()) {
            assert_eq!(a_cell.content, b_cell.content, "{at}");
            let (a, b) = (a.style(a_cell.style), b.style(b_cell.style));
            assert!(a.looks_like(b), "{at}: {a:?} {b:?}");
        }
    }
    // What Kernova does not show of a format: the angle of F1, and that
    // the empty F6 is not locked.
    edit(&mut again, |tx| {
        tx.update_style(sheet, area("F1:F6"), |style| style.italic = true)
    });
    let parts = unpack(&xlsx(&again));
    let part = |name: &str| {
        let (_, bytes) = parts.iter().find(|(known, _)| known == name).unwrap();
        parse(bytes).unwrap()
    };
    let (styles, cells) = (part("xl/styles.xml"), part("xl/worksheets/sheet1.xml"));
    let format = |place: &str| {
        let rows = cells.child("x:sheetData").unwrap().elements();
        let cell = rows
            .flat_map(|row| row.elements())
            .find(|cell| cell.attr("r") == Some(place))
            .unwrap();
        let index: usize = cell.attr("s").unwrap().parse().unwrap();
        styles
            .child("x:cellXfs")
            .unwrap()
            .elements()
            .nth(index)
            .unwrap()
    };
    let turned = format("F1").child("x:alignment").unwrap();
    assert_eq!(turned.attr("textRotation"), Some("45"));
    let open = format("F6").child("x:protection").unwrap();
    assert_eq!(open.attr("locked"), Some("0"));
}

/// The copy for after a crash is made without writing the Excel file.
#[test]
fn a_recovery_copy_goes_on_where_the_workbook_was() {
    let source = rich();
    let mut workbook = open(&source);
    let sheet = workbook.sheets()[0].id();
    edit(&mut workbook, |tx| {
        tx.insert_rows(sheet, 1, 2)?;
        tx.update_style(sheet, area("F1:F7"), |style| style.bold = true)
    });
    let copy = import_workbook(&export_workbook_copy(&workbook).unwrap()).unwrap();
    assert_eq!(copy.source().unwrap().bytes(), source);
    assert_eq!(xlsx(&copy), xlsx(&workbook));
}

#[test]
fn deleted_text_does_not_hide_in_the_kns() {
    let mut workbook = open(&rich());
    let hidden = workbook.sheets()[3].id();
    edit(&mut workbook, |tx| tx.clear_contents(hidden, area("A2")));
    let package = unpack(&export_workbook(&workbook).unwrap());
    let (_, office) = package
        .iter()
        .find(|(name, _)| name == "office/workbook.xlsx")
        .unwrap();
    for (name, bytes) in package.iter().cloned().chain(unpack(office)) {
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("请勿外传"), "{name}");
    }
}

/// Notes that no edits can have left are not followed, and the workbook
/// opens all the same.
#[test]
fn a_damaged_note_about_the_office_file_is_left_alone() {
    let workbook = open(&rich());
    for notes in [
        "nonsense",
        r#"{"trail":[{"shift":{"sheet":1,"rows":true,"at":4000000000,"count":1}}]}"#,
        r#"{"trail":[{"move":{"from":1,"range":"A1:B2","to":1,"at":"XFD1048576"}}]}"#,
        r#"{"trail":[{"sort":{"sheet":1,"range":"A1:A3","rows":true,"places":[0,0,9]}}]}"#,
    ] {
        let mut parts = unpack(&export_workbook(&workbook).unwrap());
        for (name, bytes) in &mut parts {
            if name == "office/workbook.json" {
                *bytes = notes.as_bytes().to_vec();
            }
        }
        let again = import_workbook(&pack(&parts)).unwrap();
        assert!(again.source().is_none(), "{notes}");
        assert_eq!(again, workbook);
        xlsx(&again);
    }
}

#[test]
fn a_workbook_made_in_kernova_takes_no_office_file() {
    let mut workbook = Workbook::new();
    let sheet = workbook.sheets()[0].id();
    edit(&mut workbook, |tx| {
        tx.set_input(sheet, CellRef::new(0, 0), "1")
    });
    let package = unpack(&export_workbook(&workbook).unwrap());
    assert!(package.iter().all(|(name, _)| !name.starts_with("office/")));
}

#[test]
fn only_a_workbook_older_versions_refuse_asks_for_a_newer_one() {
    let version = |workbook: &Workbook| {
        let parts = unpack(&export_workbook(workbook).unwrap());
        let (_, manifest) = parts.iter().find(|(n, _)| n == "manifest.json").unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(manifest).unwrap();
        manifest["version"].as_u64().unwrap()
    };
    assert_eq!(version(&Workbook::new()), 1);
    let workbook = open(&rich());
    assert!(!workbook.styles()[0].is_default());
    assert_eq!(version(&workbook), 2);
}
