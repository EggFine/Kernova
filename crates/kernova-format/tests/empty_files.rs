//! An empty file with Kernova's own extension, as a file manager's 新建
//! makes, opens as a blank file of its kind; any other empty file is still
//! refused.

use kernova_format::{Format, PresentationFormat, WorkbookFormat};
use std::path::PathBuf;

fn empty(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kernova-empty-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("make the folder");
    let path = dir.join(name);
    std::fs::write(&path, b"").expect("write the empty file");
    path
}

#[test]
fn an_empty_knd_is_a_blank_document() {
    let (format, imported) = kernova_format::open(&empty("空.knd")).expect("opens");
    assert_eq!(format, Format::Native);
    assert!(imported.warnings.is_empty());
    assert_eq!(imported.document.plain_text(), "");
}

#[test]
fn an_empty_kns_is_a_blank_workbook() {
    let (format, imported) = kernova_format::workbook::open(&empty("空.kns")).expect("opens");
    assert_eq!(format, WorkbookFormat::Native);
    assert!(imported.warnings.is_empty());
    assert_eq!(imported.workbook.sheets().len(), 1);
}

#[test]
fn an_empty_knp_is_a_blank_presentation_with_a_title_slide() {
    let (format, imported) = kernova_format::presentation::open(&empty("空.knp")).expect("opens");
    assert_eq!(format, PresentationFormat::Native);
    assert!(imported.warnings.is_empty());
    assert_eq!(imported.presentation.slides().len(), 1);
}

#[test]
fn other_empty_files_are_still_refused() {
    assert!(kernova_format::open(&empty("空.docx")).is_err());
    assert!(kernova_format::workbook::open(&empty("空.xlsx")).is_err());
    assert!(kernova_format::presentation::open(&empty("空.pptx")).is_err());
}
