//! The fixture is a short bilingual document with a bold run, a 2x2 table
//! and a numbered list, saved by LibreOffice Writer with its MS Word 97 filter.

use kernova_format::{FileKind, Format, FormatError, export, import, open, save};
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::path::Path;

const WORD: &[u8] = include_bytes!("fixtures/word97.doc");

#[test]
fn binary_word_is_editable_after_import_and_can_be_saved_as_docx() {
    assert_eq!(FileKind::sniff(WORD), Some(FileKind::Document));
    assert_eq!(Format::sniff(WORD), Some(Format::Doc));
    let imported = import(Format::Doc, WORD).unwrap();
    let text = imported.document.plain_text();
    for part in ["会议纪要", "第一项", "Review 简报", "手册", "文末。"] {
        assert!(text.contains(part), "{text}");
    }
    assert_eq!(imported.document.tables().len(), 1);
    let check_list = |doc: &kernova_document::Document| {
        let md = String::from_utf8(export(Format::Markdown, doc).unwrap()).unwrap();
        assert!(md.contains("1. 核对数量\n2. 通知参会人"), "{md}");
    };
    check_list(&imported.document);
    assert!(imported.document.paragraphs().any(|(_, paragraph)| {
        paragraph
            .runs
            .iter()
            .any(|run| run.text == "第一项" && run.props.bold == Some(true))
    }));
    assert!(imported.warnings.iter().any(|w| w.contains("另存为")));
    for format in [Format::Docx, Format::Native] {
        let bytes = export(format, &imported.document).unwrap();
        let again = import(format, &bytes).unwrap().document;
        assert_eq!(again.plain_text(), text);
        assert_eq!(again.tables().len(), 1);
        check_list(&again);
    }
}

#[test]
fn never_writes_a_docx_or_native_package_over_a_doc() {
    let path = std::env::temp_dir().join(format!("kernova-legacy-{}.DOC", std::process::id()));
    std::fs::write(&path, WORD).unwrap();
    let (format, read) = open(&path).unwrap();
    assert_eq!(format, Format::Doc);
    assert!(!format.can_save());
    assert!(matches!(
        export(format, &read.document),
        Err(FormatError::ImportOnly)
    ));
    for output in [format, Format::Docx, Format::Native] {
        assert!(matches!(
            save(&path, output, &read.document),
            Err(FormatError::ImportOnly)
        ));
    }
    assert!(matches!(
        kernova_format::save_pdf(&path, b"%PDF-".to_vec()),
        Err(FormatError::ImportOnly)
    ));
    #[cfg(unix)]
    {
        let link = path.with_extension("docx");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(matches!(
            save(&link, Format::Docx, &read.document),
            Err(FormatError::ImportOnly)
        ));
        std::fs::remove_file(link).unwrap();
    }
    assert_eq!(std::fs::read(&path).unwrap(), WORD);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn rejects_wrong_damaged_and_encrypted_inputs() {
    let mut xls = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    xls.create_stream("/Workbook").unwrap();
    let bytes = xls.into_inner().into_inner();
    assert_eq!(FileKind::detect(Path::new("other.xls"), &bytes), None);
    for wrong in [&bytes[..], &WORD[..100], b"not Word"] {
        assert!(import(Format::Doc, wrong).is_err());
    }
    let mut encrypted = cfb::CompoundFile::open(Cursor::new(WORD.to_vec())).unwrap();
    {
        let mut stream = encrypted.open_stream("/WordDocument").unwrap();
        stream.seek(SeekFrom::Start(10)).unwrap();
        stream.write_all(&0x0100u16.to_le_bytes()).unwrap();
    }
    let error = import(Format::Doc, &encrypted.into_inner().into_inner()).unwrap_err();
    assert!(error.to_string().contains("加密"), "{error}");
}
