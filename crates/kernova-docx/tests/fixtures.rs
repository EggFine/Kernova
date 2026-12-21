//! Importing files written by other programs.

use kernova_document::{Color, Document, ListKind, Paragraph, StyleId};

fn fixture(name: &str) -> kernova_document::Imported {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    kernova_docx::import(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn paragraph<'a>(doc: &'a Document, text: &str) -> &'a Paragraph {
    doc.paragraphs()
        .map(|(_, p)| p)
        .find(|p| p.text() == text)
        .unwrap_or_else(|| panic!("no paragraph {text:?} in {:?}", doc.plain_text()))
}

/// `python-docx-sample.docx` was made with python-docx 1.2 and its default
/// template: `add_heading` levels 0 to 2, runs with bold, italic, underline,
/// color, size and fonts (one with an `w:eastAsia` font), the `List Bullet`,
/// `List Bullet 2` and `List Number` styles, a hand-built `w:hyperlink`, a
/// 2×3 "Table Grid" table, a page break added with `add_break` and a
/// `Quote` paragraph, plus core properties.
#[test]
fn python_docx_sample() {
    let imported = fixture("python-docx-sample.docx");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let doc = imported.document;
    // The table keeps its grid, its "Table Grid" borders and the style's
    // single-spaced cells.
    assert_eq!(doc.tables().len(), 1);
    let (&table, grid) = doc.tables().iter().next().unwrap();
    assert_eq!((grid.rows.len(), grid.columns.len()), (2, 3));
    assert!(grid.borders);
    let cells: Vec<&kernova_document::Paragraph> = doc
        .paragraphs()
        .map(|(_, p)| p)
        .filter(|p| p.cell.is_some_and(|cell| cell.table == table))
        .collect();
    assert_eq!(cells.len(), 6);
    assert_eq!(cells[0].props.space_after, Some(0.0));
    let texts: Vec<String> = doc.paragraphs().map(|(_, p)| p.text()).collect();
    assert_eq!(
        texts,
        [
            "Sample Document",
            "Introduction",
            "This paragraph has bold, italic, underlined red 14pt and Courier text.",
            "中文段落，使用宋体。",
            "Lists",
            "First bullet",
            "Second bullet",
            "Nested bullet",
            "First number",
            "Second number",
            "See the documentation.",
            "Table",
            "Name",
            "Age",
            "City",
            "Alice",
            "30",
            "北京",
            "Before the break.\u{c}",
            "After the page break.",
            "A closing quote.",
        ]
    );

    assert_eq!(paragraph(&doc, "Sample Document").style, StyleId::TITLE);
    let intro = paragraph(&doc, "Introduction");
    assert_eq!(intro.style, StyleId::heading(1));
    assert_eq!(doc.heading_level(intro), Some(1));
    assert_eq!(doc.heading_level(paragraph(&doc, "Lists")), Some(2));
    assert_eq!(paragraph(&doc, "A closing quote.").style, StyleId::QUOTE);

    let formatted = paragraph(
        &doc,
        "This paragraph has bold, italic, underlined red 14pt and Courier text.",
    );
    let run = |text: &str| {
        &formatted
            .runs
            .iter()
            .find(|r| r.text == text)
            .unwrap()
            .props
    };
    assert_eq!(run("bold").bold, Some(true));
    assert_eq!(run("italic").italic, Some(true));
    let red = run("underlined red 14pt");
    assert_eq!(red.underline, Some(true));
    assert_eq!(red.font_size, Some(14.0));
    assert_eq!(red.color, Some(Color::rgb(0xC0, 0, 0)));
    assert_eq!(run("Courier").font_family.as_deref(), Some("Courier New"));

    let chinese = paragraph(&doc, "中文段落，使用宋体。");
    assert_eq!(chinese.props.first_line_indent, Some(21.0));
    assert_eq!(
        chinese.runs[0].props.font_family_east_asia.as_deref(),
        Some("宋体")
    );

    // List styles carry their numbering.
    let first = paragraph(&doc, "First bullet").list.unwrap();
    assert_eq!(paragraph(&doc, "Second bullet").list, Some(first));
    assert_eq!(doc.list(first.list).unwrap().kind, ListKind::Bullet);
    let number = paragraph(&doc, "First number").list.unwrap();
    assert_eq!(doc.list(number.list).unwrap().kind, ListKind::Ordered);
    assert_eq!(doc.list(number.list).unwrap().start, 1);
    assert!(paragraph(&doc, "Nested bullet").list.is_some());

    let link = paragraph(&doc, "See the documentation.");
    let target = link
        .runs
        .iter()
        .find(|r| r.text == "the documentation")
        .unwrap();
    assert_eq!(
        target.props.link.as_deref(),
        Some("https://python-docx.readthedocs.io/")
    );
    assert_eq!(target.props.style, Some(StyleId::HYPERLINK));

    // The template's styles: Normal from the document defaults, Letter page.
    let normal = doc.styles().get(&StyleId::NORMAL).unwrap();
    assert_eq!(normal.run.font_size, Some(11.0));
    assert_eq!(normal.paragraph.space_after, Some(10.0));
    assert_eq!(doc.page().width, 612.0);
    assert_eq!(doc.page().height, 792.0);
    assert_eq!(doc.page().margins.left, 90.0);
    assert_eq!(
        doc.meta().title.as_deref(),
        Some("Sample generated by python-docx")
    );
    assert_eq!(doc.meta().author.as_deref(), Some("Kernova tests"));
}

/// `libreoffice-resaved.docx` is this crate's export of the round-trip test
/// document, opened and saved again as DOCX by LibreOffice 7, which writes
/// hyperlinks as fields and page breaks as breaks at paragraph ends.
#[test]
fn libreoffice_resaved_export() {
    let imported = fixture("libreoffice-resaved.docx");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let doc = imported.document;
    assert_eq!(paragraph(&doc, "Kernova 文档").style, StyleId::TITLE);
    for level in 1..=6 {
        let heading = paragraph(&doc, &format!("Heading {level} 标题"));
        assert_eq!(heading.style, StyleId::heading(level));
    }
    assert_eq!(paragraph(&doc, "A quote").style, StyleId::QUOTE);
    assert_eq!(
        paragraph(&doc, "fn main() {}\n    body").style,
        StyleId::CODE_BLOCK
    );

    let links = paragraph(
        &doc,
        "Links: example bold part, again, anchor, mail, 中文链接",
    );
    let link = |text: &str| {
        links
            .runs
            .iter()
            .find(|r| r.text == text)
            .and_then(|r| r.props.link.clone())
    };
    assert_eq!(
        link("example").as_deref(),
        Some("https://example.com/a?b=1&c=2#frag")
    );
    assert_eq!(link("anchor").as_deref(), Some("#section-2"));
    assert_eq!(
        link("中文链接").as_deref(),
        Some("https://例子.cn/路径?q=中文")
    );

    let rich = paragraph(&doc, "Plain, bold not bold everything2 code()");
    let everything = &rich
        .runs
        .iter()
        .find(|r| r.text == " everything")
        .unwrap()
        .props;
    assert_eq!(everything.style, Some(StyleId::new("StrongRed")));
    assert_eq!(everything.strikethrough, Some(true));
    assert_eq!(everything.color, Some(Color::rgb(0x12, 0x34, 0x56)));

    let item = |text: &str| paragraph(&doc, text).list.unwrap();
    assert_eq!(item("bullet nested").level, 1);
    assert_eq!(item("bullet deepest").level, 8);
    assert_eq!(item("bullet one").list, item("bullet deepest").list);
    assert_eq!(doc.list(item("number three").list).unwrap().start, 3);
    assert_ne!(item("number three").list, item("restart one").list);
    assert_eq!(doc.page().width, 792.0);
    assert_eq!(doc.meta().author.as_deref(), Some("张三"));
}

/// `word-superscript.docx` was saved by Chinese Microsoft 365 Word, driven
/// over COM: "E = mc2 和 H2O" with the first 2 set as superscript and the
/// second as subscript.
#[test]
fn word_superscript_and_subscript() {
    use kernova_document::VerticalAlign;
    let imported = fixture("word-superscript.docx");
    let doc = imported.document;
    let paragraph = paragraph(&doc, "E = mc2 和 H2O");
    let aligned: Vec<(&str, Option<VerticalAlign>)> = paragraph
        .runs
        .iter()
        .map(|run| (run.text.as_str(), run.props.vertical_align))
        .filter(|(_, align)| align.is_some())
        .collect();
    assert_eq!(
        aligned,
        [
            ("2", Some(VerticalAlign::Superscript)),
            ("2", Some(VerticalAlign::Subscript)),
        ]
    );
    // And back out to DOCX and in again, as Kernova saves it.
    let bytes = kernova_docx::export(&doc).expect("export");
    let again = kernova_docx::import(&bytes).expect("import").document;
    assert_eq!(
        paragraph_of(&again).runs,
        paragraph.runs,
        "the superscript and subscript survive saving"
    );
}

fn paragraph_of(doc: &Document) -> &Paragraph {
    doc.paragraphs()
        .map(|(_, p)| p)
        .find(|p| !p.text().is_empty())
        .expect("a paragraph with text")
}
