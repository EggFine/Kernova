//! What an Office file holds besides what Kernova shows survives a stay in
//! one of Kernova's own files.

use kernova_document::{BlockId, Document, Position, Range};
use kernova_format::native::{
    self, export_presentation, export_presentation_copy, export_workbook, export_workbook_copy,
    import_presentation, import_workbook,
};
use kernova_format::workbook::{WorkbookFormat, export, import};
use kernova_format::{Card, Format};
use kernova_ooxml::xml::parse;
use kernova_sheet::{CellRange, CellRef, Origin, Tx, Workbook};
use kernova_slides::{Frame, Presentation, Shape, ShapeKind};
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
    let again = import_workbook(&export_workbook(&open(&source)).unwrap())
        .unwrap()
        .0;
    assert_eq!(xlsx(&again), source);
    // And a second time.
    let again = import_workbook(&export_workbook(&again).unwrap())
        .unwrap()
        .0;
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
    let mut again = import_workbook(&export_workbook(&workbook).unwrap())
        .unwrap()
        .0;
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
    let copy = import_workbook(&export_workbook_copy(&workbook).unwrap())
        .unwrap()
        .0;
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
        let again = import_workbook(&pack(&parts)).unwrap().0;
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

// ----- Presentations -----------------------------------------------------------

/// The deck with a bit of everything that `kernova-pptx` tests with.
fn deck() -> Vec<u8> {
    let text = include_str!("../../kernova-pptx/tests/fixtures/rich.txt").replace("\r\n", "\n");
    let parts: Vec<(String, Vec<u8>)> = format!("\n{text}")
        .split("\n### ")
        .skip(1)
        .map(|section| {
            let (name, body) = section.split_once('\n').unwrap();
            let body = body.trim_end();
            let is_hex = [".png", ".xlsx", ".mp4", ".m4a"]
                .iter()
                .any(|end| name.ends_with(end));
            let bytes = if is_hex {
                let hex = |at| u8::from_str_radix(&body[at..at + 2], 16).unwrap();
                (0..body.len()).step_by(2).map(hex).collect()
            } else {
                body.as_bytes().to_vec()
            };
            (name.to_owned(), bytes)
        })
        .collect();
    pack(&parts)
}

fn open_deck(bytes: &[u8]) -> Presentation {
    kernova_pptx::import(bytes).unwrap().presentation
}

fn pptx(presentation: &Presentation) -> Vec<u8> {
    kernova_pptx::export(presentation).unwrap()
}

fn through_knp(presentation: &Presentation) -> Presentation {
    let (again, warnings) =
        import_presentation(&export_presentation(presentation).unwrap()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(again, presentation.without_unused());
    again
}

fn named<'p>(presentation: &'p Presentation, name: &str) -> &'p Shape {
    let mut shapes = presentation.slides().iter().flat_map(|slide| &slide.shapes);
    shapes.find(|shape| shape.name == name).unwrap()
}

fn part(package: &[u8], name: &str) -> String {
    let parts = unpack(package);
    let (_, bytes) = parts.iter().find(|(known, _)| known == name).unwrap();
    String::from_utf8(bytes.clone()).unwrap()
}

const CHART_SLIDE: &str = "ppt/slides/slide3.xml";

#[test]
fn a_powerpoint_file_comes_out_of_a_knp_as_it_went_in() {
    let source = deck();
    let again = through_knp(&open_deck(&source));
    assert_eq!(pptx(&again), source);
    let again = through_knp(&again);
    assert_eq!(pptx(&again), source);
}

/// The picture that stands for a chart is drawn for the size the chart had
/// when its file was read; what it stands for is what counts.
#[test]
fn a_chart_made_larger_is_still_a_chart_after_the_stay() {
    let mut presentation = open_deck(&deck());
    let (chart, title) = (
        named(&presentation, "图表 3").id,
        presentation.slides()[2].shapes[0].id,
    );
    let edit = |presentation: &mut Presentation, frame, text: &str| {
        presentation
            .edit(kernova_slides::Origin::User, |tx| {
                tx.set_frame(chart, frame)?;
                tx.set_text(title, text)
            })
            .unwrap();
    };
    let frame = Frame::new(500_000, 1_500_000, 3_000_000, 4_500_000);
    edit(&mut presentation, frame, "图表和图示，改过");
    let direct = pptx(&presentation);
    for copy in [
        export_presentation(&presentation).unwrap(),
        export_presentation_copy(&presentation).unwrap(),
    ] {
        let mut again = import_presentation(&copy).unwrap().0;
        assert_eq!(part(&pptx(&again), CHART_SLIDE), part(&direct, CHART_SLIDE));
        edit(&mut again, Frame::new(0, 0, 6_000_000, 2_000_000), "又改");
        let slide = part(&pptx(&again), CHART_SLIDE);
        assert!(
            slide.contains("<c:chart ") && slide.contains("又改"),
            "{slide}"
        );
        assert!(slide.contains("cx=\"6000000\" cy=\"2000000\""));
        assert!(slide.contains("p14:prism"));
    }
}

/// An effect that only the PowerPoint file knows goes on more slides, before
/// a stay in a .knp and after it.
#[test]
fn an_effect_of_the_file_goes_on_other_slides_after_the_stay() {
    let mut presentation = open_deck(&deck());
    let ids: Vec<_> = presentation.slides().iter().map(|slide| slide.id).collect();
    let prism = presentation.slides()[2].transition;
    assert!(prism.unwrap().other.is_some());
    let put = |presentation: &mut Presentation, slide| {
        presentation
            .edit(kernova_slides::Origin::User, |tx| {
                tx.set_transition(slide, prism)
            })
            .unwrap();
    };
    put(&mut presentation, ids[0]);
    let mut again = through_knp(&presentation);
    assert_eq!(again.slides()[0].transition, prism);
    put(&mut again, ids[1]);
    let package = pptx(&again);
    for slide in 1..=3 {
        let slide = part(&package, &format!("ppt/slides/slide{slide}.xml"));
        assert!(slide.contains("<p14:prism isInverted=\"1\"/>"), "{slide}");
    }
}

/// The copy for after a crash is made without writing the PowerPoint file,
/// as long as that is all there is to take along.
#[test]
fn a_recovery_copy_goes_on_where_the_presentation_was() {
    let source = deck();
    let mut presentation = open_deck(&source);
    let ids: Vec<_> = presentation.slides().iter().map(|slide| slide.id).collect();
    presentation
        .edit(kernova_slides::Origin::User, |tx| {
            tx.delete_slide(ids[1])?;
            tx.move_slide(ids[4], 0)?;
            tx.duplicate_slide(ids[2])
        })
        .unwrap();
    let copy = import_presentation(&export_presentation_copy(&presentation).unwrap());
    let copy = copy.unwrap().0;
    assert_eq!(copy.source().unwrap().bytes(), source);
    assert_eq!(pptx(&copy), pptx(&presentation));

    // A chart from elsewhere is in the copy as well.
    let other = open_deck(&source);
    let mut chart = named(&other, "图表 3").clone();
    let card = other.images()[&chart.image().unwrap()].clone();
    presentation
        .edit(kernova_slides::Origin::User, |tx| {
            let image = tx.add_image(card)?;
            if let ShapeKind::Picture(picture) = &mut chart.kind {
                picture.image = image;
            }
            tx.add_shape(ids[0], chart.clone())
        })
        .unwrap();
    let copy = import_presentation(&export_presentation_copy(&presentation).unwrap());
    let slide = part(&pptx(&copy.unwrap().0), "ppt/slides/slide1.xml");
    assert!(slide.contains("<c:chart "), "{slide}");
}

#[test]
fn deleted_text_does_not_hide_in_the_knp() {
    let mut presentation = open_deck(&deck());
    let slide = presentation.slides()[1].id;
    presentation
        .edit(kernova_slides::Origin::User, |tx| tx.delete_slide(slide))
        .unwrap();
    let package = unpack(&export_presentation(&presentation).unwrap());
    let (_, office) = package
        .iter()
        .find(|(name, _)| name == "office/presentation.pptx")
        .unwrap();
    for (name, bytes) in package.iter().cloned().chain(unpack(office)) {
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("第二条"), "{name}");
    }
}

#[test]
fn a_damaged_note_about_the_powerpoint_file_is_left_alone() {
    let presentation = open_deck(&deck());
    let slides = |shapes: &str| {
        let counts = presentation.slides().iter().map(|slide| slide.shapes.len());
        let slides: Vec<String> = counts
            .map(|count| {
                format!(
                    "{{\"from\":99,\"shapes\":[{}]}}",
                    vec![shapes; count].join(",")
                )
            })
            .collect();
        format!("{{\"slides\":[{}]}}", slides.join(","))
    };
    for (notes, restored) in [
        ("nonsense".to_owned(), false),
        ("{}".to_owned(), false),
        (r#"{"slides":[{"from":1,"shapes":[1]}]}"#.to_owned(), false),
        (slides("4000000000"), true),
        (slides("0"), true),
        (slides("1"), true),
    ] {
        let mut parts = unpack(&export_presentation(&presentation).unwrap());
        for (name, bytes) in &mut parts {
            if name == "office/presentation.json" {
                *bytes = notes.as_bytes().to_vec();
            }
        }
        let again = import_presentation(&pack(&parts)).unwrap().0;
        assert_eq!(again.source().is_some(), restored, "{notes}");
        assert_eq!(again, presentation);
        // Nothing of this stops either file from being written.
        let _ = kernova_pptx::export(&again);
        export_presentation(&again).unwrap();
    }
}

#[test]
fn a_presentation_made_in_kernova_takes_no_office_file() {
    let mut presentation = Presentation::new();
    presentation
        .edit(kernova_slides::Origin::User, |tx| {
            tx.add_slide(0, kernova_slides::Layout::Title)
        })
        .unwrap();
    let package = unpack(&export_presentation(&presentation).unwrap());
    assert!(package.iter().all(|(name, _)| !name.starts_with("office/")));
}

/// The document with a bit of everything that `kernova-docx` tests with.
fn letter() -> Vec<u8> {
    let text = include_str!("../../kernova-docx/tests/fixtures/rich.txt").replace("\r\n", "\n");
    let parts: Vec<(String, Vec<u8>)> = format!("\n{text}")
        .split("\n### ")
        .skip(1)
        .map(|section| {
            let (name, body) = section.split_once('\n').unwrap();
            let body = body.trim_end_matches('\n');
            let is_hex = [".png", ".xlsx", ".bin"]
                .iter()
                .any(|end| name.ends_with(end));
            let bytes = if is_hex {
                (0..body.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&body[i..i + 2], 16).unwrap())
                    .collect()
            } else {
                body.as_bytes().to_vec()
            };
            (name.to_owned(), bytes)
        })
        .collect();
    pack(&parts)
}

fn open_letter(bytes: &[u8]) -> Document {
    kernova_docx::import(bytes).unwrap().document
}

fn docx(doc: &Document) -> Vec<u8> {
    kernova_docx::export(doc).unwrap()
}

fn through_knd(doc: &Document) -> Document {
    let file = native::export(doc).unwrap();
    let again = native::import(&file).unwrap();
    assert!(again.warnings.is_empty());
    // What is stored needs nothing to be brought up to date.
    let inside = unpack(&file);
    let find = |name: &str| inside.iter().find(|(own, _)| own == name).unwrap();
    let (_, stored) = find("office/document.docx");
    let (written, ids) = kernova_docx::export_source(&again.document)
        .unwrap()
        .unwrap();
    assert_eq!(unpack(&written.bytes), unpack(stored));
    let notes: serde_json::Value = serde_json::from_slice(&find("office/document.json").1).unwrap();
    assert_eq!(notes["ids"], serde_json::json!(ids));
    again.document
}

fn change<T>(
    doc: &mut Document,
    f: impl FnOnce(&mut kernova_document::Tx) -> Result<T, kernova_document::EditError>,
) {
    doc.edit(kernova_document::Origin::User, f).unwrap();
}

/// The first paragraph with a text, and the place after the text in it.
fn after(doc: &Document, text: &str) -> Position {
    let mut found = doc.all_paragraphs().filter_map(|(id, paragraph)| {
        let own = paragraph.text();
        let at = own.find(text)? + text.len();
        Some((id, at))
    });
    let (block, offset): (BlockId, usize) = found.next().unwrap();
    Position::new(block, offset)
}

#[test]
fn a_word_file_comes_out_of_a_knd_as_it_went_in() {
    let source = letter();
    let again = through_knd(&open_letter(&source));
    assert_eq!(docx(&again), source);
    assert_eq!(docx(&through_knd(&again)), source);
}

#[test]
fn edits_of_a_word_file_before_and_after_the_stay_add_up() {
    let mut doc = open_letter(&letter());
    // A copy of what has a footnote and an endnote before the first of
    // them, so that the notes have other numbers; some text gone; a row.
    let (noted, end) = (after(&doc, "普通的字").block, after(&doc, "第一章 总则"));
    let copy = doc.paragraph(noted).unwrap().clone();
    let amount = doc.paragraph(after(&doc, "材料").block).unwrap();
    let table = amount.cell.unwrap().table;
    let list = after(&doc, "第一条");
    change(&mut doc, |tx| {
        tx.insert_paragraphs(Some(end.block), vec![copy])?;
        tx.insert_rows(table, 1, 1)?;
        tx.delete(Range::new(Position::new(list.block, 0), list))
    });
    let direct = unpack(&docx(&doc));
    let again = through_knd(&doc);
    assert_eq!(unpack(&docx(&again)), direct);
    // The same edits give the same file in both.
    let both = [doc, again].map(|mut doc| {
        let (at, name) = (after(&doc, "网页"), after(&doc, "张三"));
        change(&mut doc, |tx| {
            tx.insert_text(at, "和别处")?;
            tx.delete(Range::new(Position::new(name.block, 0), name))
        });
        unpack(&docx(&doc))
    });
    assert_eq!(both[0], both[1]);
    let (_, body) = both[0]
        .iter()
        .find(|(name, _)| name == "word/document.xml")
        .unwrap();
    let body = String::from_utf8_lossy(body);
    assert!(body.contains("和别处") && body.contains("<w:sdt>") && body.contains("<m:oMath>"));
    let (_, notes) = both[0]
        .iter()
        .find(|(name, _)| name == "word/footnotes.xml")
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(notes).matches("脚注里的话").count(),
        2
    );
}

/// The copy for after a crash is made without writing the Word file.
#[test]
fn a_recovery_copy_goes_on_where_the_document_was() {
    let source = letter();
    let mut doc = open_letter(&source);
    let at = after(&doc, "第二条");
    change(&mut doc, |tx| tx.insert_text(at, "：新的"));
    let copy = native::import(&native::export_copy(&doc).unwrap())
        .unwrap()
        .document;
    assert_eq!(copy.source().unwrap().bytes(), source);
    assert_eq!(docx(&copy), docx(&doc));
}

#[test]
fn deleted_text_does_not_hide_in_the_knd() {
    let mut doc = open_letter(&letter());
    let mark = after(&doc, "主题色");
    let mark = Range::new(mark, Position::new(mark.block, mark.offset + 3));
    let name = after(&doc, "张三");
    change(&mut doc, |tx| {
        tx.delete(mark)?;
        tx.delete(Range::new(Position::new(name.block, 0), name))
    });
    let package = unpack(&native::export(&doc).unwrap());
    let (_, office) = package
        .iter()
        .find(|(name, _)| name == "office/document.docx")
        .unwrap();
    for (name, bytes) in package.iter().cloned().chain(unpack(office)) {
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains("脚注里的话") && !text.contains("张三"),
            "{name}"
        );
    }
}

/// Notes that say nothing right are not a reason not to open the document,
/// which still says what it says.
#[test]
fn a_damaged_note_about_the_word_file_is_left_alone() {
    let source = letter();
    let mut doc = open_letter(&source);
    let at = after(&doc, "第二条");
    change(&mut doc, |tx| tx.insert_text(at, "：新的"));
    for notes in [
        "nonsense",
        r#"{"ids":[]}"#,
        r#"{"ids":[1]}"#,
        r#"{"ids":[1,18446744073709551615,3]}"#,
        r#"{"ids":[1,2,7,7]}"#,
        r#"{"ids":[1,30,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1]}"#,
    ] {
        let mut parts = unpack(&native::export(&doc).unwrap());
        for (name, bytes) in &mut parts {
            if name == "office/document.json" {
                *bytes = notes.as_bytes().to_vec();
            }
        }
        let again = native::import(&pack(&parts)).unwrap().document;
        assert_eq!(again.source().is_none(), notes == "nonsense", "{notes}");
        let texts = |doc: &Document| -> Vec<String> {
            doc.all_paragraphs()
                .map(|(_, paragraph)| paragraph.text())
                .collect()
        };
        assert_eq!(texts(&again), texts(&doc), "{notes}");
        let back = open_letter(&docx(&again));
        assert_eq!(texts(&back), texts(&doc), "{notes}");
    }
}

/// The pictures that stand for charts and the like are none of the file's,
/// and a real one is.
#[test]
fn markdown_has_the_pictures_of_a_word_file_but_no_cards() {
    let doc = open_letter(&letter());
    let shown = doc
        .paragraphs()
        .flat_map(|(_, p)| p.images().collect::<Vec<_>>());
    let bytes = shown.map(|(_, image)| doc.image(image.image).unwrap().bytes.clone());
    let (cards, pictures): (Vec<_>, Vec<_>) = bytes.partition(|bytes| Card::of(bytes).is_some());
    assert!(!cards.is_empty() && !pictures.is_empty());
    let markdown = kernova_format::export(Format::Markdown, &doc).unwrap();
    let markdown = String::from_utf8(markdown).unwrap();
    assert_eq!(markdown.matches("](data:image/").count(), pictures.len());
}

#[test]
fn a_document_made_in_kernova_takes_no_office_file() {
    let mut doc = Document::new();
    let first = doc.all_paragraphs().next().unwrap().0;
    change(&mut doc, |tx| {
        tx.insert_text(Position::new(first, 0), "你好")
    });
    let package = unpack(&native::export(&doc).unwrap());
    assert!(package.iter().all(|(name, _)| !name.starts_with("office/")));
}
