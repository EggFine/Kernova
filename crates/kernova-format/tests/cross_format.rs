//! Documents moving between formats keep what both formats can hold.

use kernova_document::{Document, ListKind, StyleId};
use kernova_format::{Format, export, import, open, save};
use std::path::{Path, PathBuf};

const SAMPLE_MARKDOWN: &str = "\
# 季度报告

这是**第一段**，包含*斜体*、`代码`和[链接](https://example.com)。

## 要点

- 第一项
- 第二项
  1. 子项一
  2. 子项二

> 引用的一段话。

```
fn main() {}
```

---

最后一段。
";

fn convert(doc: &Document, format: Format) -> Document {
    let bytes = export(format, doc).unwrap();
    import(format, &bytes).unwrap().document
}

/// Style, text and list membership of a paragraph.
type OutlineEntry = (String, String, Option<(ListKind, u8)>);

fn outline(doc: &Document) -> Vec<OutlineEntry> {
    doc.paragraphs()
        .map(|(_, p)| {
            let list = p
                .list
                .map(|list| (doc.list(list.list).unwrap().kind, list.level));
            (p.style.as_str().to_owned(), p.text(), list)
        })
        .collect()
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../kernova-docx/tests/fixtures")
        .join(name)
}

#[test]
fn markdown_survives_a_trip_through_docx_and_native() {
    let from_markdown = import(Format::Markdown, SAMPLE_MARKDOWN.as_bytes())
        .unwrap()
        .document;
    let through_docx = convert(&from_markdown, Format::Docx);
    let through_native = convert(&through_docx, Format::Native);
    assert_eq!(outline(&through_native), outline(&from_markdown));

    let back = String::from_utf8(export(Format::Markdown, &through_native).unwrap()).unwrap();
    let direct = String::from_utf8(export(Format::Markdown, &from_markdown).unwrap()).unwrap();
    assert_eq!(back, direct);
    assert!(back.contains("# 季度报告"));
    assert!(back.contains("**第一段**"));
    assert!(back.contains("[链接](https://example.com)"));
}

#[test]
fn docx_keeps_structure_through_markdown() {
    let doc = import(Format::Markdown, SAMPLE_MARKDOWN.as_bytes())
        .unwrap()
        .document;
    let docx = convert(&doc, Format::Docx);
    let headings: Vec<String> = docx
        .paragraphs()
        .filter(|(_, p)| docx.heading_level(p).is_some())
        .map(|(_, p)| p.text())
        .collect();
    assert_eq!(headings, ["季度报告", "要点"]);
    let code = docx
        .paragraphs()
        .find(|(_, p)| p.style == StyleId::CODE_BLOCK)
        .unwrap();
    assert_eq!(code.1.text(), "fn main() {}");
}

#[test]
fn real_docx_saves_and_reopens_as_native() {
    let (format, imported) = open(&fixture("python-docx-sample.docx")).unwrap();
    assert_eq!(format, Format::Docx);
    assert!(!imported.document.plain_text().is_empty());

    let dir = std::env::temp_dir().join(format!("kernova-cross-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sample.knd");
    save(&path, Format::Native, &imported.document).unwrap();
    let (format, reopened) = open(&path).unwrap();
    assert_eq!(format, Format::Native);
    assert_eq!(reopened.document, imported.document);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_are_recognized_by_content() {
    let bytes = std::fs::read(fixture("libreoffice-resaved.docx")).unwrap();
    assert_eq!(Format::sniff(&bytes), Some(Format::Docx));
    let native = export(Format::Native, &Document::new()).unwrap();
    assert_eq!(Format::sniff(&native), Some(Format::Native));
}

#[test]
fn markdown_bytes_with_bom_or_bad_utf8() {
    let with_bom = "\u{feff}# 标题".as_bytes();
    let imported = import(Format::Markdown, with_bom).unwrap();
    assert_eq!(imported.document.plain_text(), "标题");
    assert!(imported.warnings.is_empty());

    let broken = b"caf\xE9 au lait";
    let imported = import(Format::Markdown, broken).unwrap();
    assert!(imported.document.plain_text().starts_with("caf"));
    assert!(imported.warnings[0].contains("UTF-8"));
}
