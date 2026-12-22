//! Export followed by import gives the document back.

mod common;

use common::{assert_well_formed, part, unzip};
use kernova_document::{
    Alignment, Color, Document, LineSpacing, ListDef, ListRef, Margins, Metadata, PageSetup,
    Paragraph, ParagraphProps, Run, RunProps, Style, StyleId, StyleKind, Styles, VerticalAlign,
};

fn bold() -> RunProps {
    RunProps {
        bold: Some(true),
        ..Default::default()
    }
}

fn link(url: &str) -> RunProps {
    RunProps {
        style: Some(StyleId::HYPERLINK),
        link: Some(url.into()),
        ..Default::default()
    }
}

/// A document using every feature the exporter supports. Lengths are whole
/// twips so the round trip is exact.
fn full_document() -> Document {
    let mut builder = Document::builder();
    builder.meta = Metadata {
        title: Some("年度报告 <Draft> & \"Notes\"".into()),
        author: Some("张三".into()),
        subject: Some("Subject".into()),
        keywords: Some("docx, 测试".into()),
        description: Some("A description\nover two lines".into()),
    };
    builder.page = PageSetup {
        width: 792.0,
        height: 612.0,
        margins: Margins {
            top: 54.0,
            right: 63.5,
            bottom: 54.0,
            left: 63.5,
            header: 30.0,
            footer: 30.05,
        },
    };

    let mut styles = Styles::builtin();
    let mut body = Style::paragraph(StyleId::new("BodyIndent"), "正文首行缩进");
    body.next = Some(StyleId::new("BodyIndent"));
    body.paragraph = ParagraphProps {
        alignment: Some(Alignment::Justify),
        first_line_indent: Some(21.0),
        line_spacing: Some(LineSpacing::Exact(20.0)),
        ..Default::default()
    };
    body.run.font_family_east_asia = Some("仿宋".into());
    body.run.font_size = Some(16.0);
    styles.insert(body);
    let mut chapter = Style::paragraph(StyleId::new("Chapter"), "Chapter");
    chapter.based_on = Some(StyleId::heading(1));
    chapter.outline_level = Some(0);
    chapter.paragraph.page_break_before = Some(true);
    chapter.run.color = Some(Color::rgb(0x1F, 0x4E, 0x79));
    styles.insert(chapter);
    let mut emphasis = Style::character(StyleId::new("Strong"), "Strong Emphasis");
    emphasis.run = RunProps {
        bold: Some(true),
        italic: Some(false),
        underline: Some(true),
        highlight: Some(Color::rgb(0xFF, 0xFF, 0x00)),
        ..Default::default()
    };
    styles.insert(emphasis);
    let mut derived = Style::character(StyleId::new("StrongRed"), "Strong Red");
    derived.based_on = Some(StyleId::new("Strong"));
    derived.run.color = Some(Color::rgb(0xC0, 0, 0));
    styles.insert(derived);
    builder.styles = styles;

    let bullets = builder.add_list(ListDef::bullet());
    let numbers = builder.add_list(ListDef::ordered(3));
    let restarted = builder.add_list(ListDef::ordered(1));

    builder
        .push(Paragraph::with_text("Kernova 文档").with_style(StyleId::TITLE))
        .push(Paragraph::with_text("Chapter one").with_style(StyleId::new("Chapter")));
    for level in 1..=6 {
        builder.push(
            Paragraph::with_text(format!("Heading {level} 标题"))
                .with_style(StyleId::heading(level)),
        );
    }
    builder.push(
        Paragraph::new()
            .with_run(Run::new("Plain, "))
            .with_run(Run::styled("bold", bold()))
            .with_run(Run::styled(
                " not bold",
                RunProps {
                    bold: Some(false),
                    italic: Some(false),
                    underline: Some(false),
                    strikethrough: Some(false),
                    vertical_align: Some(VerticalAlign::Baseline),
                    ..Default::default()
                },
            ))
            .with_run(Run::styled(
                " everything",
                RunProps {
                    style: Some(StyleId::new("StrongRed")),
                    bold: Some(true),
                    italic: Some(true),
                    underline: Some(true),
                    strikethrough: Some(true),
                    vertical_align: Some(VerticalAlign::Superscript),
                    font_family: Some("Times New Roman".into()),
                    font_family_east_asia: Some("宋体".into()),
                    font_size: Some(10.5),
                    color: Some(Color::rgb(0x12, 0x34, 0x56)),
                    highlight: Some(Color::rgb(0xF2, 0xF2, 0xF2)),
                    link: None,
                    image: None,
                },
            ))
            .with_run(Run::styled(
                "2",
                RunProps {
                    vertical_align: Some(VerticalAlign::Subscript),
                    highlight: Some(Color::rgb(0, 0xFF, 0)),
                    ..Default::default()
                },
            ))
            .with_run(Run::styled(
                " code()",
                RunProps {
                    style: Some(StyleId::INLINE_CODE),
                    ..Default::default()
                },
            )),
    );
    builder.push(
        Paragraph::new()
            .with_run(Run::new("Links: "))
            .with_run(Run::styled(
                "example",
                link("https://example.com/a?b=1&c=2#frag"),
            ))
            .with_run(Run::styled(
                " bold part",
                RunProps {
                    bold: Some(true),
                    ..link("https://example.com/a?b=1&c=2#frag")
                },
            ))
            .with_run(Run::new(", "))
            .with_run(Run::styled(
                "again",
                link("https://example.com/a?b=1&c=2#frag"),
            ))
            .with_run(Run::new(", "))
            .with_run(Run::styled("anchor", link("#section-2")))
            .with_run(Run::new(", "))
            .with_run(Run::styled("mail", link("mailto:someone@example.com")))
            .with_run(Run::new(", "))
            .with_run(Run::styled("中文链接", link("https://例子.cn/路径?q=中文"))),
    );
    builder.push(Paragraph::with_text(
        "  Lines\nand\ttabs\u{c}after a page break, 中文 <tags> & \"quotes\" 'apos'  ",
    ));
    builder.push(Paragraph::with_text("\u{c}"));
    builder.push(Paragraph::new());
    for (text, list, level) in [
        ("bullet one", bullets, 0),
        ("bullet nested", bullets, 1),
        ("bullet deepest", bullets, 8),
        ("number three", numbers, 0),
        ("number nested", numbers, 2),
        ("restart one", restarted, 0),
    ] {
        builder.push(Paragraph::with_text(text).with_list(ListRef { list, level }));
    }
    builder.push(Paragraph::with_text("A quote").with_style(StyleId::QUOTE));
    builder.push(Paragraph::with_text("fn main() {}\n    body").with_style(StyleId::CODE_BLOCK));
    builder.push(Paragraph::new().with_style(StyleId::HORIZONTAL_RULE));
    builder.push(Paragraph::with_text("首行缩进的正文。").with_style(StyleId::new("BodyIndent")));

    let paragraph_props = [
        ParagraphProps {
            alignment: Some(Alignment::Left),
            indent_left: Some(36.0),
            indent_right: Some(18.5),
            first_line_indent: Some(-18.0),
            space_before: Some(12.0),
            space_after: Some(0.0),
            line_spacing: Some(LineSpacing::Multiple(1.5)),
            page_break_before: Some(false),
            keep_with_next: Some(true),
            keep_lines: Some(true),
            widow_control: Some(false),
        },
        ParagraphProps {
            alignment: Some(Alignment::Center),
            first_line_indent: Some(24.0),
            line_spacing: Some(LineSpacing::AtLeast(14.0)),
            page_break_before: Some(true),
            keep_with_next: Some(false),
            keep_lines: Some(false),
            widow_control: Some(true),
            ..Default::default()
        },
        ParagraphProps {
            alignment: Some(Alignment::Right),
            indent_left: Some(-10.0),
            line_spacing: Some(LineSpacing::Exact(28.0)),
            ..Default::default()
        },
        ParagraphProps {
            alignment: Some(Alignment::Justify),
            first_line_indent: Some(0.0),
            line_spacing: Some(LineSpacing::Multiple(2.0)),
            ..Default::default()
        },
    ];
    for (index, props) in paragraph_props.into_iter().enumerate() {
        let mut paragraph = Paragraph::with_text(format!("Formatted paragraph {index}"));
        paragraph.props = props;
        builder.push(paragraph);
    }
    let mut item = Paragraph::with_text("list item with its own indent").with_list(ListRef {
        list: numbers,
        level: 1,
    });
    item.props.indent_left = Some(50.0);
    builder.push(item);
    builder.build()
}

#[test]
fn full_document_round_trips_exactly() {
    let doc = full_document();
    let bytes = kernova_docx::export(&doc).unwrap();
    let imported = kernova_docx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let back = imported.document;

    assert_eq!(back.meta(), doc.meta());
    assert_eq!(back.page(), doc.page());
    assert_eq!(back.lists(), doc.lists());
    for style in doc.styles().iter() {
        assert_eq!(
            back.styles().get(&style.id),
            Some(style),
            "style {}",
            style.id
        );
    }
    assert_eq!(back.styles(), doc.styles());
    let original: Vec<&Paragraph> = doc.paragraphs().map(|(_, p)| p).collect();
    let imported: Vec<&Paragraph> = back.paragraphs().map(|(_, p)| p).collect();
    assert_eq!(imported.len(), original.len());
    for (index, (a, b)) in imported.iter().zip(&original).enumerate() {
        assert_eq!(a.text(), b.text(), "text of paragraph {index}");
        assert_eq!(a, b, "paragraph {index}");
    }
    assert_eq!(back, doc);
}

#[test]
fn export_is_deterministic_and_idempotent() {
    let doc = full_document();
    let first = kernova_docx::export(&doc).unwrap();
    assert!(kernova_docx::export(&doc).unwrap() == first);
    let back = kernova_docx::import(&first).unwrap().document;
    assert!(kernova_docx::export(&back).unwrap() == first);
}

#[test]
fn default_document_round_trips_within_twip_rounding() {
    let mut builder = Document::builder();
    builder.push(Paragraph::with_text("A4 page"));
    let doc = builder.build();
    let back = kernova_docx::import(&kernova_docx::export(&doc).unwrap())
        .unwrap()
        .document;
    let close = |a: f32, b: f32| (a - b).abs() <= 0.025 + f32::EPSILON;
    let (a, b) = (back.page(), doc.page());
    assert!(close(a.width, b.width), "{} vs {}", a.width, b.width);
    assert!(close(a.height, b.height));
    for (x, y) in [
        (a.margins.top, b.margins.top),
        (a.margins.right, b.margins.right),
        (a.margins.bottom, b.margins.bottom),
        (a.margins.left, b.margins.left),
        (a.margins.header, b.margins.header),
        (a.margins.footer, b.margins.footer),
    ] {
        assert!(close(x, y), "{x} vs {y}");
    }
    assert_eq!(back.styles(), doc.styles());
    assert_eq!(back.plain_text(), "A4 page");
    assert_eq!(back.meta(), &Metadata::default());
    assert!(back.lists().is_empty());
}

#[test]
fn empty_document_exports() {
    let doc = Document::new();
    let bytes = kernova_docx::export(&doc).unwrap();
    let back = kernova_docx::import(&bytes).unwrap().document;
    assert_eq!(back.blocks().len(), 1);
    assert_eq!(back.plain_text(), "");
}

#[test]
fn exported_parts_are_well_formed_and_complete() {
    let bytes = kernova_docx::export(&full_document()).unwrap();
    let parts = unzip(&bytes);
    let names: Vec<&str> = parts.iter().map(|(name, _)| name.as_str()).collect();
    for expected in [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/document.xml",
        "word/styles.xml",
        "word/numbering.xml",
        "word/settings.xml",
        "word/_rels/document.xml.rels",
        "docProps/core.xml",
        "docProps/app.xml",
    ] {
        assert!(names.contains(&expected), "missing {expected}: {names:?}");
    }
    for (name, xml) in &parts {
        assert_well_formed(name, xml);
    }

    let content_types = part(&bytes, "[Content_Types].xml").unwrap();
    for (name, _) in &parts {
        if name.ends_with(".rels") || name == "[Content_Types].xml" {
            continue;
        }
        assert!(
            content_types.contains(&format!("PartName=\"/{name}\"")),
            "{name} has no content type"
        );
    }

    let styles = part(&bytes, "word/styles.xml").unwrap();
    for name in [
        "Normal",
        "Title",
        "heading 1",
        "heading 6",
        "Quote",
        "Hyperlink",
        "Code Block",
    ] {
        assert!(
            styles.contains(&format!("<w:name w:val=\"{name}\"/>")),
            "style name {name}"
        );
    }
    assert!(styles.contains("<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">"));
    assert!(styles.contains("<w:outlineLvl w:val=\"0\"/>"));
    assert!(styles.contains("<w:pBdr><w:bottom"));

    let document = part(&bytes, "word/document.xml").unwrap();
    assert!(document.contains("<w:br w:type=\"page\"/>"));
    assert!(document.contains("<w:t xml:space=\"preserve\">  Lines</w:t><w:br/>"));
    assert!(document.contains("<w:b w:val=\"0\"/>"));
    assert!(document.contains("<w:hyperlink w:anchor=\"section-2\">"));
    assert!(document.contains("w:orient=\"landscape\""));
    // Consecutive runs with one link share a hyperlink; the second use of
    // the same target shares its relationship.
    assert_eq!(document.matches("<w:hyperlink r:id=\"rId10\">").count(), 2);
    let rels = part(&bytes, "word/_rels/document.xml.rels").unwrap();
    assert_eq!(rels.matches("TargetMode=\"External\"").count(), 3);
    assert!(rels.contains("Target=\"https://example.com/a?b=1&amp;c=2#frag\""));

    let numbering = part(&bytes, "word/numbering.xml").unwrap();
    assert_eq!(numbering.matches("<w:abstractNum ").count(), 3);
    assert_eq!(numbering.matches("<w:num ").count(), 3);
    assert!(numbering.contains("<w:lvlText w:val=\"%1.\"/>"));
    assert!(numbering.contains("<w:start w:val=\"3\"/>"));

    let core = part(&bytes, "docProps/core.xml").unwrap();
    assert!(core.contains("<dc:creator>张三</dc:creator>"));
    assert!(core.contains("&lt;Draft&gt; &amp;"));
}

#[test]
fn numbering_is_written_only_for_lists() {
    let doc = Document::new();
    let bytes = kernova_docx::export(&doc).unwrap();
    assert!(part(&bytes, "word/numbering.xml").is_none());
    let content_types = part(&bytes, "[Content_Types].xml").unwrap();
    assert!(!content_types.contains("numbering"));
    let rels = part(&bytes, "word/_rels/document.xml.rels").unwrap();
    assert!(!rels.contains("numbering"));
}

#[test]
fn invalid_characters_and_odd_values_still_make_valid_xml() {
    let mut builder = Document::builder();
    let mut paragraph = Paragraph::with_text("bell\u{7} nul\u{0} cr\r ok \u{FFFF}");
    paragraph.props.indent_left = Some(f32::NAN);
    paragraph.props.space_before = Some(-5.0);
    paragraph.props.line_spacing = Some(LineSpacing::Multiple(f32::INFINITY));
    paragraph.runs[0].props.font_size = Some(-3.0);
    paragraph.runs[0].props.link = Some("   ".into());
    builder.push(paragraph);
    builder.push(Paragraph::new().with_run(Run::styled(
        "bare hash",
        RunProps {
            link: Some("#".into()),
            ..Default::default()
        },
    )));
    let mut odd = Style::paragraph(StyleId::new("Odd & <Style>"), "heading 1");
    odd.based_on = Some(StyleId::new("Missing"));
    odd.next = Some(StyleId::INLINE_CODE);
    builder.styles.insert(odd);
    builder.page.width = -1.0;
    let doc = builder.build();
    let bytes = kernova_docx::export(&doc).unwrap();
    for (name, xml) in unzip(&bytes) {
        assert_well_formed(&name, &xml);
    }
    let back = kernova_docx::import(&bytes).unwrap().document;
    assert_eq!(back.plain_text(), "bell nul cr ok \nbare hash");
    let document = part(&bytes, "word/document.xml").unwrap();
    assert!(!document.contains("<w:hyperlink"));
    // The custom style that took a built-in name keeps its own identity.
    let odd = back.styles().get(&StyleId::new("Odd & <Style>")).unwrap();
    assert_eq!(odd.kind, StyleKind::Paragraph);
    assert_eq!(odd.based_on, None);
    assert_eq!(odd.next, None);
    assert_eq!(
        back.styles().get(&StyleId::heading(1)).unwrap().name,
        "Heading 1"
    );
}

/// Leaves the exported sample where external tools (python-docx,
/// LibreOffice) can check it: `target/tmp/kernova-docx-full.docx`.
#[test]
fn writes_sample_for_external_validation() {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("kernova-docx-full.docx");
    std::fs::write(&path, kernova_docx::export(&full_document()).unwrap()).unwrap();
}

#[test]
fn pictures_round_trip() {
    use kernova_document::{IMAGE_CHAR, ImageData, InlineImage, Origin};
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 0, 64, 0, 0, 0, 32, 8, 6, 0, 0, 0]);
    let mut doc = Document::new();
    let start = doc.start();
    doc.edit(Origin::User, |tx| {
        let image = tx.add_image(ImageData::from_bytes(png.clone()).unwrap())?;
        let at = tx.insert_text(start, "图前")?;
        let shown = InlineImage {
            image,
            width: 120.0,
            height: 60.0,
        };
        let at = tx.insert_image(at, shown)?;
        let at = tx.insert_text(at, "图后")?;
        // The same picture shown twice is stored once.
        tx.insert_image(
            at,
            InlineImage {
                width: 30.0,
                height: 15.0,
                ..shown
            },
        )
    })
    .unwrap();

    let bytes = kernova_docx::export(&doc).unwrap();
    let imported = kernova_docx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let back = imported.document;
    assert_eq!(back.images().len(), 1);
    let (_, picture) = back.images().iter().next().unwrap();
    assert_eq!(&picture.bytes[..], &png[..]);
    let paragraph = back.paragraphs().next().unwrap().1;
    assert_eq!(
        paragraph.text(),
        format!("图前{IMAGE_CHAR}图后{IMAGE_CHAR}")
    );
    let sizes: Vec<(f32, f32)> = paragraph
        .images()
        .map(|(_, image)| (image.width, image.height))
        .collect();
    assert_eq!(sizes, [(120.0, 60.0), (30.0, 15.0)]);
}

#[test]
fn tables_round_trip() {
    use kernova_document::{Origin, TableDef};
    let mut doc = Document::new();
    let start = doc.start();
    let (table, _) = doc
        .edit(Origin::User, |tx| {
            let at = tx.insert_text(start, "前文")?;
            let (table, first) = tx.insert_table(at, TableDef::new(2, 3, 300.0))?;
            tx.insert_text(first, "甲")?;
            tx.update_table(table, |grid| {
                grid.rows[0].header = true;
                grid.columns[0].width = 60.0;
            })?;
            Ok(table)
        })
        .unwrap();
    let blocks: Vec<_> = doc.paragraphs().map(|(id, _)| id).collect();
    doc.edit(Origin::User, |tx| {
        let at = kernova_document::Position::new(blocks[2], 0);
        let at = tx.insert_text(at, "乙")?;
        tx.split_block(at)?;
        tx.insert_text(kernova_document::Position::new(blocks[6], 0), "末格")
    })
    .unwrap();

    let bytes = kernova_docx::export(&doc).unwrap();
    let imported = kernova_docx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let back = imported.document;
    let grid = back.tables().values().next().unwrap();
    let original = doc.table(table).unwrap();
    assert_eq!(grid.rows.len(), 2);
    assert!(grid.rows[0].header && !grid.rows[1].header);
    let widths: Vec<f32> = grid.columns.iter().map(|c| c.width).collect();
    let expected: Vec<f32> = original.columns.iter().map(|c| c.width).collect();
    assert_eq!(widths, expected);
    assert!(grid.borders);
    let cells: Vec<(String, Option<(usize, usize)>)> = back
        .paragraphs()
        .map(|(_, p)| {
            let cell = p
                .cell
                .and_then(|cell| back.table(cell.table)?.cell_index(cell));
            (p.text(), cell)
        })
        .collect();
    assert_eq!(
        cells,
        [
            ("前文".into(), None),
            ("甲".into(), Some((0, 0))),
            ("乙".into(), Some((0, 1))),
            (String::new(), Some((0, 1))),
            (String::new(), Some((0, 2))),
            (String::new(), Some((1, 0))),
            (String::new(), Some((1, 1))),
            ("末格".into(), Some((1, 2))),
            (String::new(), None),
        ]
    );
    let xml = part(&bytes, "word/document.xml").unwrap();
    assert_well_formed("word/document.xml", &xml);
    assert!(xml.contains("<w:tblHeader/>"), "{xml}");
}

#[test]
fn headers_and_footers_round_trip() {
    use kernova_document::{Alignment, HeaderFooter, Origin, PageText};
    let mut doc = Document::new();
    let header_footer = HeaderFooter {
        header: Some(PageText::from_template("年度报告", Alignment::Right)),
        footer: Some(PageText::from_template(
            "第 {page} 页，共 {pages} 页",
            Alignment::Center,
        )),
        different_first_page: true,
    };
    doc.edit(Origin::User, |tx| {
        tx.set_header_footer(header_footer.clone())
    })
    .unwrap();
    let bytes = kernova_docx::export(&doc).unwrap();
    for name in ["word/header1.xml", "word/footer2.xml", "word/document.xml"] {
        let xml = part(&bytes, name).unwrap_or_else(|| panic!("no {name}"));
        assert_well_formed(name, &xml);
    }
    let document = part(&bytes, "word/document.xml").unwrap();
    assert!(document.contains("<w:titlePg/>"), "{document}");
    let imported = kernova_docx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert_eq!(imported.document.header_footer(), &header_footer);
}

#[test]
fn merged_cells_round_trip() {
    use kernova_document::{Origin, Position, TableDef};
    let mut doc = Document::new();
    let start = doc.start();
    let table = doc
        .edit(Origin::User, |tx| {
            let (table, first) = tx.insert_table(start, TableDef::new(3, 3, 300.0))?;
            tx.insert_text(first, "合并")?;
            tx.merge_cells(table, 0..2, 0..2)?;
            tx.merge_cells(table, 2..3, 1..3)?;
            Ok(table)
        })
        .unwrap()
        .0;
    let last = doc.cell_blocks(doc.table(table).unwrap().cell_at(table, 2, 1).unwrap())[0];
    doc.edit(Origin::User, |tx| {
        tx.insert_text(Position::new(last, 0), "底行")
    })
    .unwrap();

    let bytes = kernova_docx::export(&doc).unwrap();
    let xml = part(&bytes, "word/document.xml").unwrap();
    assert_well_formed("word/document.xml", &xml);
    assert!(xml.contains(r#"<w:vMerge w:val="restart"/>"#), "{xml}");
    let imported = kernova_docx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let back = imported.document;
    let grid = back.tables().values().next().unwrap();
    assert_eq!(grid.areas(), [(0..2, 0..2), (2..3, 1..3)]);
    let texts: Vec<String> = back
        .paragraphs()
        .filter(|(_, p)| p.cell.is_some())
        .map(|(_, p)| p.text())
        .collect();
    assert_eq!(texts, ["合并", "", "", "", "底行"]);
}
