//! Writing workbooks as PDF, and reading the PDF back to check its pages
//! and text. These use the platform's real text system.

use gpui_kit::{TextSystem, WindowTextSystem};
use kernova_editor::fonts::FontBook;
use kernova_editor::sheet_pdf::export_workbook_pdf;
use kernova_sheet::{CellRef, CellStyle, Color, Origin, Workbook};
use std::sync::Arc;

fn text_system() -> (WindowTextSystem, FontBook) {
    let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(
        gpui_kit::platform::current_text_system(),
    )));
    let fonts = FontBook::new(text_system.all_font_names());
    (text_system, fonts)
}

fn pdf_text(bytes: &[u8]) -> String {
    let imported = kernova_pdf::import(bytes).expect("the PDF reads back");
    imported
        .document
        .plain_text()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect()
}

fn at(text: &str) -> CellRef {
    text.parse().unwrap()
}

#[test]
fn prints_values_as_shown() {
    let (text_system, fonts) = text_system();
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    wb.edit(Origin::User, |tx| {
        tx.set_input(sheet, at("A1"), "产品")?;
        tx.set_input(sheet, at("B1"), "金额")?;
        tx.set_input(sheet, at("A2"), "苹果")?;
        tx.set_input(sheet, at("B2"), "1,234.5")?;
        tx.set_input(sheet, at("B3"), "=B2*2")?;
        tx.set_input(sheet, at("C3"), "=1/0")?;
        tx.set_input(sheet, at("A4"), "50%")?;
        tx.set_input(
            sheet,
            at("A5"),
            "a long line of text that runs over its neighbours",
        )?;
        tx.merge(sheet, "A7:C8".parse().unwrap())?;
        tx.set_input(sheet, at("A7"), "合并标题")?;
        tx.set_style(
            sheet,
            "A1:B1".parse().unwrap(),
            CellStyle {
                bold: true,
                fill: Some(Color::rgb(0xFF, 0xFF, 0)),
                borders: kernova_sheet::Borders::all_thin(),
                ..CellStyle::default()
            },
        )?;
        // A hidden sheet is not printed, nor an empty one.
        let hidden = tx.add_sheet(Some("隐藏"), None)?;
        tx.set_input(hidden, at("A1"), "secret")?;
        tx.set_sheet_hidden(hidden, true)?;
        tx.add_sheet(Some("空"), None)?;
        Ok(())
    })
    .unwrap();
    let pdf = export_workbook_pdf(&wb, &fonts, &text_system).unwrap();
    assert_eq!(pdf.pages, 1);
    let text = pdf_text(&pdf.bytes);
    for expected in [
        "产品",
        "金额",
        "苹果",
        "1,234.50",
        "2469",
        "#DIV/0!",
        "50%",
        "合并标题",
        "alonglineoftext",
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    assert!(!text.contains("secret"));
}

#[test]
fn pages_go_down_then_over() {
    let (text_system, fonts) = text_system();
    let mut wb = Workbook::new();
    let sheet = wb.sheets()[0].id();
    // 120 rows of 15 points: three pages down; 12 columns of 48 points:
    // two pages across.
    wb.edit(Origin::User, |tx| {
        for row in 0..120u32 {
            for col in [0u32, 11] {
                tx.set_input(
                    sheet,
                    CellRef::new(row, col),
                    &format!("r{}c{}", row + 1, col + 1),
                )?;
            }
        }
        Ok(())
    })
    .unwrap();
    let pdf = export_workbook_pdf(&wb, &fonts, &text_system).unwrap();
    assert_eq!(pdf.pages, 6);
    let imported = kernova_pdf::import(&pdf.bytes).unwrap();
    let page = imported.document.page();
    assert_eq!((page.width.round(), page.height.round()), (595.0, 842.0));
    // The first column's cells come first, all of them, then the last's.
    let text = pdf_text(&pdf.bytes);
    let first_c12 = text.find("r1c12").unwrap();
    let last_c1 = text.find("r120c1").unwrap();
    assert!(last_c1 < first_c12);
}

#[test]
fn nothing_to_print_is_an_error() {
    let (text_system, fonts) = text_system();
    let wb = Workbook::new();
    assert!(export_workbook_pdf(&wb, &fonts, &text_system).is_err());
}

#[test]
fn prints_a_file_libreoffice_wrote() {
    let (text_system, fonts) = text_system();
    let path = format!(
        "{}/../kernova-xlsx/tests/fixtures/libreoffice-sample.xlsx",
        env!("CARGO_MANIFEST_DIR")
    );
    let wb = kernova_xlsx::import(&std::fs::read(path).unwrap())
        .unwrap()
        .workbook;
    let pdf = export_workbook_pdf(&wb, &fonts, &text_system).unwrap();
    assert_eq!(pdf.pages, 2);
    let text = pdf_text(&pdf.bytes);
    for expected in [
        "苹果",
        "3,703.50",
        "12.5%",
        "2024-01-15",
        "7429.5",
        "苹果-17",
        "多",
    ] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
}
