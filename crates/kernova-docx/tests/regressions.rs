//! Files that once used too much memory or time, or came back changed.

mod common;

use common::{Docx, R, W, with_parts};
use kernova_document::{
    CellRef, Document, FieldNames, ImageData, InlineImage, LineSpacing, PageEdge, PageKind,
    PageStories, PageText, Paragraph, Run, RunProps, SectionId, StyleId, TableDef,
};
use std::io::{Cursor, Read};

/// A PNG header of 64 by 32 pixels, padded to `padding` more bytes.
fn png(padding: usize) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 64, 0, 0, 0, 32, 8, 6, 0, 0, 0]);
    png.resize(png.len() + padding, 0);
    png
}

/// The text of one part of a package that may hold pictures.
fn part(bytes: &[u8], name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name(name)
        .ok()?
        .read_to_string(&mut text)
        .unwrap();
    Some(text)
}

fn image_rel(id: &str, target: &str) -> String {
    format!(
        r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{target}"/>"#
    )
}

/// An inline picture of `cx` by `cy` EMU showing relationship `id`, with
/// `extra` inside its `pic:blipFill`.
fn drawing(id: &str, cx: &str, cy: &str, extra: &str) -> String {
    format!(
        r#"<w:r><w:drawing><wp:inline><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="1" name="p"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="{id}"/>{extra}<a:stretch><a:fillRect/></a:stretch></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

fn simple(body: &str) -> Vec<u8> {
    Docx {
        body,
        styles: None,
        numbering: None,
        extra_rels: "",
        core: None,
    }
    .build()
}

#[test]
fn many_relationships_to_one_picture_read_it_once() {
    let rels: String = (0..60)
        .map(|i| image_rel(&format!("rIdI{i}"), "media/big.png"))
        .collect();
    let body: String = (0..60)
        .map(|i| drawing(&format!("rIdI{i}"), "127000", "127000", ""))
        .collect();
    let body = format!("<w:p>{body}</w:p>");
    let docx = Docx {
        body: &body,
        styles: None,
        numbering: None,
        extra_rels: &rels,
        core: None,
    }
    .build();
    let bytes = with_parts(&docx, &[("word/media/big.png", &png(1 << 20))]);
    let imported = kernova_docx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    // One picture, shown sixty times.
    assert_eq!(imported.document.images().len(), 1);
    let (_, paragraph) = imported.document.paragraphs().next().unwrap();
    assert_eq!(paragraph.images().count(), 60);
}

#[test]
fn picture_extents_stay_finite_and_in_range() {
    let body = format!(
        "<w:p>{}{}</w:p>",
        drawing("rIdP", "inf", "1e300", ""),
        drawing("rIdP", "1e300", "1e300", "")
    );
    let docx = Docx {
        body: &body,
        styles: None,
        numbering: None,
        extra_rels: &image_rel("rIdP", "media/p.png"),
        core: None,
    }
    .build();
    let bytes = with_parts(&docx, &[("word/media/p.png", &png(0))]);
    let imported = kernova_docx::import(&bytes).unwrap();
    let (_, paragraph) = imported.document.paragraphs().next().unwrap();
    let sizes: Vec<(f32, f32)> = paragraph
        .images()
        .map(|(_, image)| (image.width, image.height))
        .collect();
    // An infinite extent gives the picture its natural size; a huge one
    // stops at the largest DrawingML allows.
    assert_eq!(sizes[0], (48.0, 24.0));
    assert!(sizes[1].0.is_finite() && sizes[1].0 > 2.0e9, "{sizes:?}");

    // Sizes the model holds that DrawingML cannot are written in range.
    let mut builder = Document::builder();
    let image = builder.add_image(ImageData::from_bytes(png(0)).unwrap());
    let mut paragraph = Paragraph::new();
    for (width, height) in [(f32::INFINITY, f32::NAN), (-5.0, f32::MAX)] {
        paragraph.push(Run::styled(
            kernova_document::IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(Box::new(InlineImage {
                    placement: None,
                    image,
                    width,
                    height,
                })),
                ..Default::default()
            },
        ));
    }
    builder.push(paragraph);
    let out = kernova_docx::export(&builder.build()).unwrap();
    let xml = part(&out, "word/document.xml").unwrap();
    assert_eq!(
        xml.matches(r#"<wp:extent cx="27273042316900" cy="0"/>"#)
            .count(),
        1,
        "{xml}"
    );
    assert_eq!(
        xml.matches(r#"<wp:extent cx="0" cy="27273042316900"/>"#)
            .count(),
        1,
        "{xml}"
    );
}

#[test]
fn cropped_pictures_are_reported() {
    let body = format!(
        "<w:p>{}</w:p>",
        drawing("rIdP", "1270000", "1270000", r#"<a:srcRect r="50000"/>"#)
    );
    let docx = Docx {
        body: &body,
        styles: None,
        numbering: None,
        extra_rels: &image_rel("rIdP", "media/p.png"),
        core: None,
    }
    .build();
    let bytes = with_parts(&docx, &[("word/media/p.png", &png(0))]);
    let warnings = kernova_docx::import(&bytes).unwrap().warnings;
    assert_eq!(warnings, ["裁剪过的图片先显示成完整的原图。"]);
    // An empty `a:srcRect`, as Word writes for every picture, crops nothing.
    let body = format!(
        "<w:p>{}</w:p>",
        drawing("rIdP", "1270000", "1270000", "<a:srcRect/>")
    );
    let docx = Docx {
        body: &body,
        styles: None,
        numbering: None,
        extra_rels: &image_rel("rIdP", "media/p.png"),
        core: None,
    }
    .build();
    let bytes = with_parts(&docx, &[("word/media/p.png", &png(0))]);
    assert!(kernova_docx::import(&bytes).unwrap().warnings.is_empty());
}

#[test]
fn tables_over_the_limit_are_reported() {
    let mut body = String::from(r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>"#);
    for i in 0..1005 {
        body.push_str(&format!(
            "<w:tr><w:tc><w:p><w:r><w:t>row{i}</w:t></w:r></w:p></w:tc></w:tr>"
        ));
    }
    body.push_str("</w:tbl><w:p/>");
    let imported = kernova_docx::import(&simple(&body)).unwrap();
    assert_eq!(
        imported.warnings,
        ["超过 1000 行或 1000 列的表格只显示前 1000 行和前 1000 列。"]
    );
    let table = imported.document.tables().values().next().unwrap();
    assert_eq!(table.rows.len(), 1000);
}

#[test]
fn many_merged_cells_import_and_export() {
    // 300 rows of ten two-column merges: looked up one merge at a time for
    // every cell, this took hours.
    let (rows, pairs) = (300, 10);
    let mut body = String::from("<w:tbl><w:tblGrid>");
    for _ in 0..pairs * 2 {
        body.push_str(r#"<w:gridCol w:w="400"/>"#);
    }
    body.push_str("</w:tblGrid>");
    for _ in 0..rows {
        body.push_str("<w:tr>");
        for _ in 0..pairs {
            body.push_str(r#"<w:tc><w:tcPr><w:gridSpan w:val="2"/></w:tcPr><w:p/></w:tc>"#);
        }
        body.push_str("</w:tr>");
    }
    body.push_str("</w:tbl><w:p/>");
    let imported = kernova_docx::import(&simple(&body)).unwrap();
    let table = imported.document.tables().values().next().unwrap();
    assert_eq!(table.merges.len(), rows * pairs);
    let back = kernova_docx::import(&kernova_docx::export(&imported.document).unwrap()).unwrap();
    assert_eq!(back.document.tables().values().next().unwrap(), table);

    // And from the model: merges down the first two columns of every row.
    let mut builder = Document::builder();
    let mut table = TableDef::new(1000, 10, 450.0);
    table.set_areas((0..1000).map(|row| (row..row + 1, 0..2)));
    let id = builder.add_table(table);
    builder.push(Paragraph::with_text("a").with_cell(CellRef {
        table: id,
        row: 0,
        column: 0,
    }));
    let doc = builder.build();
    let back = kernova_docx::import(&kernova_docx::export(&doc).unwrap()).unwrap();
    assert_eq!(
        back.document.tables().values().next().unwrap().merges.len(),
        1000
    );
}

#[test]
fn spacing_in_lines_wins_over_points() {
    let body = r#"<w:p><w:pPr><w:spacing w:before="0" w:beforeLines="100"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p><w:sectPr><w:docGrid w:type="lines" w:linePitch="312"/></w:sectPr>"#;
    let doc = kernova_docx::import(&simple(body)).unwrap().document;
    let (_, p) = doc.paragraphs().next().unwrap();
    assert_eq!(p.props.space_before, Some(15.6));
}

#[test]
fn default_spacing_in_lines_reaches_normal_with_indents_in_characters() {
    let bytes = Docx {
        body: r#"<w:p><w:r><w:t>x</w:t></w:r></w:p>"#,
        styles: Some(
            r#"<w:docDefaults><w:pPrDefault><w:pPr><w:spacing w:beforeLines="100" w:line="360"/></w:pPr></w:pPrDefault>
            <w:rPrDefault><w:rPr><w:sz w:val="24"/></w:rPr></w:rPrDefault></w:docDefaults>
            <w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/><w:pPr><w:ind w:firstLineChars="200"/></w:pPr></w:style>"#,
        ),
        numbering: None,
        extra_rels: "",
        core: None,
    }
    .build();
    let doc = kernova_docx::import(&bytes).unwrap().document;
    let normal = &doc.styles().get(&StyleId::NORMAL).unwrap().paragraph;
    assert_eq!(normal.space_before, Some(15.6));
    assert_eq!(normal.first_line_indent, Some(24.0));
    assert_eq!(normal.line_spacing, Some(LineSpacing::Multiple(1.5)));
}

#[test]
fn fonts_go_on_following_the_theme() {
    let theme = r#"<?xml version="1.0" encoding="UTF-8"?><a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office"><a:themeElements><a:fontScheme name="Office"><a:majorFont><a:latin typeface="等线 Light"/><a:ea typeface=""/><a:cs typeface=""/><a:font script="Hans" typeface="等线 Light"/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/><a:font script="Hans" typeface="等线"/></a:minorFont></a:fontScheme></a:themeElements></a:theme>"#;
    let docx = Docx {
        body: r#"<w:p><w:r><w:t>Hello 你好</w:t></w:r></w:p><w:p><w:r><w:rPr><w:rFonts w:asciiTheme="majorHAnsi" w:ascii="Arial" w:eastAsiaTheme="majorEastAsia"/></w:rPr><w:t>标题</w:t></w:r></w:p>"#,
        styles: Some(
            r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme="minorHAnsi" w:eastAsiaTheme="minorEastAsia" w:hAnsiTheme="minorHAnsi" w:cstheme="minorBidi"/><w:sz w:val="21"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/></w:style>"#,
        ),
        numbering: None,
        extra_rels: r#"<Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="theme/theme1.xml"/>"#,
        core: None,
    }
    .build();
    let bytes = with_parts(&docx, &[("word/theme/theme1.xml", theme.as_bytes())]);
    let imported = kernova_docx::import(&bytes).unwrap();
    let doc = &imported.document;
    let normal = &doc.styles().get(&StyleId::NORMAL).unwrap().run;
    assert_eq!(normal.font_family.as_deref(), Some("+mn-lt"));
    assert_eq!(normal.font_family_east_asia.as_deref(), Some("+mn-ea"));
    // The theme font supersedes the typeface written beside it.
    let heading = doc.paragraphs().nth(1).unwrap().1;
    let props = &heading.runs[0].props;
    assert_eq!(props.font_family.as_deref(), Some("+mj-lt"));
    let shown = doc.effective_run_props(heading, props);
    assert_eq!(shown.font_family.as_deref(), Some("等线 Light"));
    assert_eq!(shown.font_family_east_asia.as_deref(), Some("等线 Light"));

    // A file of Kernova's own has the theme too.
    let mut alone = doc.clone();
    alone.set_source(None);
    let alone = kernova_docx::export(&alone).unwrap();
    let styles = part(&alone, "word/styles.xml").unwrap();
    let names =
        r#"w:asciiTheme="minorHAnsi" w:hAnsiTheme="minorHAnsi" w:eastAsiaTheme="minorEastAsia""#;
    assert!(styles.contains(names), "{styles}");
    let back = kernova_docx::import(&alone).unwrap().document;
    assert_eq!(back.theme(), doc.theme());
    assert_eq!(back.styles(), doc.styles());
}

#[test]
fn headers_and_footers_carry_on_from_earlier_sections() {
    let body = r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH"/><w:footerReference w:type="default" r:id="rIdF"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr><w:r><w:t>第一节</w:t></w:r></w:p>
        <w:p><w:r><w:t>第二节</w:t></w:r></w:p>
        <w:sectPr><w:type w:val="nextPage"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>"#;
    let rels = r#"<Relationship Id="rIdH" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" Target="header1.xml"/><Relationship Id="rIdF" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer" Target="footer1.xml"/>"#;
    let header = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:hdr xmlns:w="{W}" xmlns:r="{R}"><w:p><w:r><w:t>公司机密</w:t></w:r></w:p></w:hdr>"#
    );
    let footer = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:ftr xmlns:w="{W}"><w:p><w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p></w:ftr>"#
    );
    let docx = Docx {
        body,
        styles: None,
        numbering: None,
        extra_rels: rels,
        core: None,
    }
    .build();
    let bytes = with_parts(
        &docx,
        &[
            ("word/header1.xml", header.as_bytes()),
            ("word/footer1.xml", footer.as_bytes()),
        ],
    );
    let imported = kernova_docx::import(&bytes).unwrap();
    // The first section has them; the last one goes on with them.
    let doc = imported.document;
    let spans = doc.section_spans();
    assert_eq!(spans.len(), 2);
    let text = |edge| {
        let story = doc.page_story(&spans, 1, edge, PageKind::Usual).unwrap();
        PageText::of_story(&doc, story)
            .unwrap()
            .template(FieldNames::English)
    };
    assert_eq!(text(PageEdge::Header), "公司机密");
    assert_eq!(text(PageEdge::Footer), "{page}");
    let last = doc.section(SectionId::LAST).unwrap();
    assert_eq!(last.headers, PageStories::default());
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
}

#[test]
fn built_in_styles_without_a_place_have_the_one_word_gives_them() {
    let styles = r#"
        <w:style w:type="paragraph" w:default="1" w:styleId="a"><w:name w:val="Normal"/><w:qFormat/></w:style>
        <w:style w:type="paragraph" w:styleId="b"><w:name w:val="Body Text"/><w:qFormat/></w:style>
        <w:style w:type="paragraph" w:styleId="t"><w:name w:val="Title"/><w:qFormat/></w:style>
        <w:style w:type="paragraph" w:styleId="1"><w:name w:val="heading 1"/><w:qFormat/></w:style>
        <w:style w:type="paragraph" w:styleId="s"><w:name w:val="Subtitle"/><w:uiPriority w:val="0"/><w:qFormat/></w:style>
        <w:style w:type="paragraph" w:styleId="n"><w:name w:val="footnote text"/></w:style>
        <w:style w:type="paragraph" w:styleId="own"><w:name w:val="图注"/><w:qFormat/></w:style>
        "#;
    let docx = Docx {
        body: "<w:p/>",
        styles: Some(styles),
        numbering: None,
        extra_rels: "",
        core: None,
    };
    let places = |doc: &Document| {
        [
            "Normal",
            "Heading 1",
            "Title",
            "Subtitle",
            "Body Text",
            "footnote text",
            "图注",
        ]
        .map(|name| {
            let style = doc.styles().iter().find(|style| style.name == name);
            let listing = style.expect(name).listing();
            (listing.priority, listing.quick, listing.until_used)
        })
    };
    let expected = [
        (0, true, false),
        (9, true, false),
        (10, true, false),
        // What the file says stands.
        (0, true, false),
        (99, true, false),
        (99, false, true),
        (0, true, false),
    ];
    let doc = kernova_docx::import(&docx.build()).unwrap().document;
    assert_eq!(places(&doc), expected);
    let again = kernova_docx::export(&doc).unwrap();
    let doc = kernova_docx::import(&again).unwrap().document;
    assert_eq!(places(&doc), expected);
}
