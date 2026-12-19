//! Broken input yields errors or warnings, never panics.

mod common;

use common::{Docx, package};
use kernova_docx::DocxError;

const DOCUMENT: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#;

const ROOT_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;

#[test]
fn not_a_zip() {
    assert!(matches!(
        kernova_docx::import(b"hello"),
        Err(DocxError::Zip(_))
    ));
    assert!(matches!(kernova_docx::import(b""), Err(DocxError::Zip(_))));
    assert!(kernova_docx::import(b"PK\x03\x04garbage").is_err());
}

#[test]
fn legacy_doc_is_explained() {
    let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    ole.resize(512, 0);
    let error = kernova_docx::import(&ole).unwrap_err();
    assert!(error.to_string().contains(".doc"), "{error}");
}

#[test]
fn missing_document_part() {
    let bytes = package(&[("hello.txt", "hi")]);
    assert!(matches!(
        kernova_docx::import(&bytes),
        Err(DocxError::Invalid(_))
    ));
    // The relationship points nowhere and there is no fallback either.
    let bytes = package(&[("_rels/.rels", ROOT_RELS)]);
    assert!(matches!(
        kernova_docx::import(&bytes),
        Err(DocxError::Invalid(_))
    ));
}

#[test]
fn missing_package_relationships_fall_back_to_the_usual_path() {
    let bytes = package(&[("word/document.xml", DOCUMENT)]);
    let doc = kernova_docx::import(&bytes).unwrap().document;
    assert_eq!(doc.plain_text(), "Hello");
}

#[test]
fn main_part_found_through_relationships() {
    let rels = ROOT_RELS.replace("word/document.xml", "/content/Main%20Doc.xml");
    let bytes = package(&[("_rels/.rels", &rels), ("content/Main Doc.xml", DOCUMENT)]);
    let doc = kernova_docx::import(&bytes).unwrap().document;
    assert_eq!(doc.plain_text(), "Hello");
}

#[test]
fn broken_document_xml() {
    for broken in [
        "<w:document><w:body><w:p></w:body></w:document>",
        "<w:document",
        "",
        "not xml at all",
        "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>",
    ] {
        let bytes = package(&[("_rels/.rels", ROOT_RELS), ("word/document.xml", broken)]);
        match kernova_docx::import(&bytes) {
            Err(DocxError::Xml { part, .. }) => assert_eq!(part, "word/document.xml"),
            other => panic!("{broken:?} gave {other:?}"),
        }
    }
}

#[test]
fn wrong_kind_of_document() {
    let workbook =
        r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>"#;
    let bytes = package(&[("_rels/.rels", ROOT_RELS), ("word/document.xml", workbook)]);
    assert!(matches!(
        kernova_docx::import(&bytes),
        Err(DocxError::Invalid(_))
    ));
    let no_body =
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;
    let bytes = package(&[("_rels/.rels", ROOT_RELS), ("word/document.xml", no_body)]);
    assert!(matches!(
        kernova_docx::import(&bytes),
        Err(DocxError::Invalid(_))
    ));
}

#[test]
fn broken_secondary_parts_are_warnings() {
    let bytes = Docx {
        body: "<w:p><w:pPr><w:numPr><w:numId w:val=\"1\"/></w:numPr></w:pPr><w:r><w:t>item</w:t></w:r></w:p>",
        styles: Some("<w:style w:type=\"paragraph\"><unclosed>"),
        numbering: Some("<w:num></w:abstractNum>"),
        extra_rels: "",
        core: Some("<cp:coreProperties"),
    }
    .build();
    let imported = kernova_docx::import(&bytes).unwrap();
    assert_eq!(imported.document.plain_text(), "item");
    assert_eq!(imported.warnings.len(), 3, "{:?}", imported.warnings);
    let (_, paragraph) = imported.document.paragraphs().next().unwrap();
    assert_eq!(paragraph.list, None);
}

#[test]
fn deeply_nested_xml_is_refused_without_overflowing() {
    let mut body = String::new();
    for _ in 0..100_000 {
        body.push_str("<w:sdt><w:sdtContent>");
    }
    let bytes = Docx {
        body: &body,
        styles: None,
        numbering: None,
        extra_rels: "",
        core: None,
    }
    .build();
    assert!(matches!(
        kernova_docx::import(&bytes),
        Err(DocxError::Xml { .. })
    ));
}

#[test]
fn nested_content_within_the_limit_is_read() {
    let open = "<w:sdt><w:sdtContent>".repeat(60);
    let close = "</w:sdtContent></w:sdt>".repeat(60);
    let body = format!("{open}<w:p><w:r><w:t>deep</w:t></w:r></w:p>{close}");
    let bytes = Docx {
        body: &body,
        styles: None,
        numbering: None,
        extra_rels: "",
        core: None,
    }
    .build();
    assert_eq!(
        kernova_docx::import(&bytes).unwrap().document.plain_text(),
        "deep"
    );
}

#[test]
fn odd_but_well_formed_values_are_ignored() {
    let body = r#"
<w:p><w:pPr><w:jc w:val="sideways"/><w:ind w:left="abc" w:firstLineChars="NaN" w:hanging="1e40"/>
  <w:spacing w:before="-20" w:line="x" w:lineRule="exact"/><w:numPr><w:ilvl w:val="-3"/><w:numId w:val="999999999999999999999"/></w:numPr></w:pPr>
  <w:r><w:rPr><w:b w:val="perhaps"/><w:sz w:val="-4"/><w:color w:val="12345"/><w:highlight w:val="purple"/><w:sym w:char="zz"/></w:rPr>
    <w:t>odd</w:t><w:sym w:char="110000"/><w:sym/><w:fldChar w:fldCharType="end"/><w:fldChar w:fldCharType="separate"/></w:r>
  <w:hyperlink><w:r><w:t> values</w:t></w:r></w:hyperlink></w:p>
<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:t>never shown</w:t></w:r></w:p>
<w:p><w:r><w:t>shown again</w:t></w:r></w:p>
<w:sectPr><w:pgSz w:w="-5" w:h="0"/><w:pgMar w:top="-1440" w:left="nope" w:gutter="360"/></w:sectPr>"#;
    let bytes = Docx {
        body,
        styles: None,
        numbering: None,
        extra_rels: "",
        core: None,
    }
    .build();
    let doc = kernova_docx::import(&bytes).unwrap().document;
    assert_eq!(doc.plain_text(), "odd values\n\nshown again");
    let (_, p) = doc.paragraphs().next().unwrap();
    assert_eq!(p.props.alignment, None);
    assert_eq!(p.props.indent_left, None);
    assert_eq!(p.props.space_before, Some(0.0));
    assert_eq!(p.props.line_spacing, None);
    assert_eq!(p.runs[0].props.bold, None);
    assert_eq!(p.runs[0].props.font_size, None);
    assert_eq!(p.runs[0].props.color, None);
    assert_eq!(p.runs[0].props.highlight, None);
    let page = doc.page();
    let a4 = kernova_document::PageSetup::a4();
    assert_eq!((page.width, page.height), (a4.width, a4.height));
    assert_eq!(page.margins.top, 72.0);
    assert_eq!(page.margins.left, a4.margins.left + 18.0);
}

/// A tiny deterministic generator, so failures can be reproduced.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

#[test]
fn mutated_xml_never_panics() {
    let sample = kernova_docx::export(&sample_document()).unwrap();
    let parts = common::unzip(&sample);
    let mut rng = Lcg(0x5EED);
    let replacements: [&[u8]; 8] = [b"<", b">", b"/", b"\"", b"&", b"w:", b"\xE4\xB8", b"0"];
    for _ in 0..400 {
        let mut mutated: Vec<(String, Vec<u8>)> = parts
            .iter()
            .map(|(name, xml)| (name.clone(), xml.clone().into_bytes()))
            .collect();
        for _ in 0..1 + rng.next() % 4 {
            let part = (rng.next() as usize) % mutated.len();
            let bytes = &mut mutated[part].1;
            if bytes.is_empty() {
                continue;
            }
            let at = (rng.next() as usize) % bytes.len();
            match rng.next() % 3 {
                0 => {
                    bytes.remove(at);
                }
                1 => {
                    let insert = replacements[(rng.next() as usize) % replacements.len()];
                    bytes.splice(at..at, insert.iter().copied());
                }
                _ => bytes.truncate(at),
            }
        }
        let strings: Vec<(String, String)> = mutated
            .into_iter()
            .map(|(name, bytes)| (name, String::from_utf8_lossy(&bytes).into_owned()))
            .collect();
        let refs: Vec<(&str, &str)> = strings
            .iter()
            .map(|(name, xml)| (name.as_str(), xml.as_str()))
            .collect();
        let _ = kernova_docx::import(&package(&refs));
    }
}

#[test]
fn damaged_zip_never_panics() {
    let sample = kernova_docx::export(&sample_document()).unwrap();
    for cut in (0..sample.len()).step_by(37) {
        let _ = kernova_docx::import(&sample[..cut]);
    }
    let mut rng = Lcg(42);
    for _ in 0..300 {
        let mut bytes = sample.clone();
        for _ in 0..1 + rng.next() % 8 {
            let at = (rng.next() as usize) % bytes.len();
            bytes[at] = rng.next() as u8;
        }
        let _ = kernova_docx::import(&bytes);
    }
}

fn sample_document() -> kernova_document::Document {
    use kernova_document::{Document, ListDef, ListRef, Paragraph, Run, RunProps, StyleId};
    let mut builder = Document::builder();
    let list = builder.add_list(ListDef::ordered(1));
    builder
        .push(Paragraph::with_text("标题").with_style(StyleId::heading(1)))
        .push(
            Paragraph::new()
                .with_run(Run::new("text "))
                .with_run(Run::styled(
                    "link",
                    RunProps {
                        link: Some("https://example.com".into()),
                        bold: Some(true),
                        ..Default::default()
                    },
                )),
        )
        .push(Paragraph::with_text("item").with_list(ListRef { list, level: 1 }));
    builder.meta.title = Some("Sample".into());
    builder.build()
}
