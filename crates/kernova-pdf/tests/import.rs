//! Reading PDFs that LibreOffice and ReportLab wrote (see
//! `fixtures/make-fixtures.py`), and PDFs made broken on purpose.

use kernova_document::{Imported, StyleId};
use kernova_pdf::{MAX_FILE_SIZE, MAX_PAGES, PdfError, import};

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn texts(imported: &Imported) -> Vec<String> {
    imported
        .document
        .paragraphs()
        .map(|(_, paragraph)| paragraph.text())
        .collect()
}

fn warned(imported: &Imported, words: &str) -> bool {
    imported
        .warnings
        .iter()
        .any(|warning| warning.contains(words))
}

const ZH1: &str = "Kernova 是一个用 Rust 编写的文字处理程序，它的目标是在中文排版上做得和 Word 一样好。这一段文字足够长，会在页面上折成好几行，导入的时候这些行应当重新合成一个段落，而且中文的行与行之间不应该多出空格。最后一句话在这里结束。";
const EN1: &str = "This English paragraph is long enough to wrap across several lines of the page. When the PDF is read back, the lines must be joined into a single paragraph again, with one space between the words that ended and started each line, and nothing lost at all.";
const EN2: &str = "The second page begins with this paragraph, which is also long enough to wrap onto a second line of text here.";
const ZH2: &str = "第二页的中文段落，用来检查分页以后的文字仍然按顺序读出，并且同样合成为一个段落，不会被拆散成很多行。";

#[test]
fn chinese_and_english_paragraphs_on_two_pages() {
    let imported = import(&fixture("libreoffice-mixed.pdf")).unwrap();
    assert_eq!(
        texts(&imported),
        [
            "第一章 概述",
            ZH1,
            EN1,
            "一、准备材料",
            "二、填写表格",
            EN2,
            ZH2
        ]
    );
    let paragraphs: Vec<_> = imported.document.paragraphs().map(|(_, p)| p).collect();
    // The chapter title is much larger than the text.
    assert_eq!(paragraphs[0].style, StyleId::heading(1));
    assert_eq!(paragraphs[1].style, StyleId::NORMAL);
    // The second page starts with a page break, and nothing else does.
    let breaks: Vec<bool> = paragraphs
        .iter()
        .map(|p| p.props.page_break_before == Some(true))
        .collect();
    assert_eq!(breaks, [false, false, false, false, false, true, false]);

    let meta = imported.document.meta();
    assert_eq!(meta.title.as_deref(), Some("混合文档 Mixed"));
    assert_eq!(meta.author.as_deref(), Some("张三"));
    assert_eq!(meta.subject.as_deref(), Some("PDF 导入测试"));
    // An A4 page.
    let page = imported.document.page();
    assert!((page.width - 595.3).abs() < 1.0 && (page.height - 841.9).abs() < 1.0);

    assert!(warned(&imported, "版面"), "{:?}", imported.warnings);
    assert!(warned(&imported, "字体"), "{:?}", imported.warnings);
    assert!(!warned(&imported, "表格"), "{:?}", imported.warnings);
    assert!(!warned(&imported, "图片"), "{:?}", imported.warnings);
}

const BODY: [&str; 4] = [
    "公文写作要求段落首行缩进两个字，段落之间没有额外的间距，文字两端对齐。这样一来，判断段落的结束就只能依靠首行的缩进和最后一行的长短，Kernova 需要正确地把这些行合成段落。",
    "第二段同样首行缩进两个字。为了让这一段也折成几行，这里多写一些内容：表格中的文字、页脚中的页码，都不应该混进正文的段落里面，而是各自成段或者被略去。",
    "第三段比较短，只有一行。",
    "第四段又是一个较长的段落，用来确认缩进的判断在连续的几个段落之间都能成立，而不会把相邻的两个段落合并在一起，也不会把一个段落拆成好几段。",
];

#[test]
fn indented_paragraphs_a_table_and_a_page_number() {
    let imported = import(&fixture("libreoffice-indented.pdf")).unwrap();
    let mut expected: Vec<&str> = BODY.to_vec();
    expected.extend([
        "下面是一张表格：",
        // A row's cells, separated by tabs.
        "项目\t数量\t说明",
        "纸张\t200\tA4 复印纸",
        "笔\t50\t黑色签字笔",
        BODY[0],
        BODY[1],
    ]);
    // The footer's page number is left out.
    assert_eq!(texts(&imported), expected);
    assert!(warned(&imported, "表格"), "{:?}", imported.warnings);
    // An A5 page.
    let page = imported.document.page();
    assert!((page.width - 419.6).abs() < 1.0 && (page.height - 595.3).abs() < 1.0);
}

#[test]
fn paragraphs_go_on_into_the_next_column() {
    let imported = import(&fixture("libreoffice-two-columns.pdf")).unwrap();
    let texts = texts(&imported);
    let mut expected: Vec<&str> = BODY.repeat(4);
    expected.extend([
        "下面是一张表格：",
        "项目\t数量\t说明",
        "纸张\t200\tA4 复印纸",
        "笔\t50\t黑色签字笔",
        BODY[0],
        BODY[1],
    ]);
    assert_eq!(texts, expected);
}

#[test]
fn fonts_that_are_not_embedded_are_read_too() {
    let imported = import(&fixture("reportlab-standard-fonts.pdf")).unwrap();
    assert_eq!(
        texts(&imported),
        [
            // The title ends with a hyphen but is a paragraph of its own.
            "Report on the inter-",
            // "inter-" and "national" are one word again; "well-known"
            // keeps its hyphen.
            "The committee met to discuss the international agreement and the well-known results of the survey, which were short.",
            // A CID font, STSong-Light, with the predefined CMap
            // UniGB-UCS2-H and no ToUnicode map.
            "这是用非嵌入的宋体写的中文段落，它跨越了两行，导入后应当合成一段。",
        ]
    );
    assert_eq!(
        imported.document.meta().title.as_deref(),
        Some("Standard fonts")
    );
}

#[test]
fn a_scan_has_no_text_and_says_so() {
    let imported = import(&fixture("libreoffice-scan.pdf")).unwrap();
    assert_eq!(texts(&imported), [""]);
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(warned(&imported, "扫描件"), "{:?}", imported.warnings);
}

#[test]
fn a_password_to_open_is_refused_and_one_for_permissions_is_not() {
    let error = import(&fixture("libreoffice-password.pdf")).unwrap_err();
    assert!(matches!(error, PdfError::Encrypted), "{error:?}");
    assert!(error.to_string().contains("密码"));
    // Encrypted with an empty password to open, as files that forbid
    // editing or printing are.
    let imported = import(&fixture("libreoffice-permissions.pdf")).unwrap();
    assert_eq!(texts(&imported)[1], ZH1);
}

#[test]
fn damaged_files_give_errors_or_what_could_be_read() {
    let good = fixture("libreoffice-mixed.pdf");
    for cut in [
        10,
        100,
        1000,
        good.len() / 4,
        good.len() / 2,
        good.len() - 200,
        good.len() - 10,
    ] {
        // Whatever comes back, nothing panics past `import`.
        let _ = import(&good[..cut]);
    }
    // Bytes overwritten here and there.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..30 {
        let mut damaged = good.clone();
        for _ in 0..40 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let at = (seed as usize) % damaged.len();
            damaged[at] = (seed >> 32) as u8;
        }
        let _ = import(&damaged);
    }
    assert!(matches!(
        import(b"%PDF-1.4\n%garbage that is not a PDF at all\n"),
        Err(PdfError::Invalid | PdfError::Damaged(_))
    ));
    assert!(matches!(
        import(&fixture("../import.rs")),
        Err(PdfError::Invalid)
    ));
}

#[test]
fn files_too_large_are_refused_before_reading() {
    let mut huge = vec![0u8; MAX_FILE_SIZE + 1];
    huge[..8].copy_from_slice(b"%PDF-1.7");
    let error = import(&huge).unwrap_err();
    assert!(matches!(error, PdfError::TooLarge(_)), "{error:?}");
    assert!(error.to_string().contains("太大"));
}

/// A PDF of the given objects (each `n 0 obj ... endobj` body, numbered
/// from 1), the first being the catalog.
fn pdf(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut body = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    body.extend(data);
    body.extend(b"\nendstream");
    body
}

fn deflate(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// A PDF of `pages` pages that all show one content stream in Helvetica.
fn pages_pdf(pages: usize, content: Vec<u8>) -> Vec<u8> {
    let kids: String = (0..pages).map(|n| format!("{} 0 R ", n + 5)).collect();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>").into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        content,
    ];
    for _ in 0..pages {
        objects.push(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R >> >> /Contents 4 0 R >>"
                .to_vec(),
        );
    }
    pdf(&objects)
}

#[test]
fn a_hand_written_pdf_is_read() {
    let content = stream(
        "",
        b"BT /F1 12 Tf 72 770 Td (Hello from a hand-written PDF.) Tj ET",
    );
    let imported = import(&pages_pdf(2, content)).unwrap();
    assert_eq!(
        texts(&imported),
        [
            "Hello from a hand-written PDF.",
            "Hello from a hand-written PDF."
        ]
    );
}

#[test]
fn a_stream_that_inflates_to_too_much_is_refused() {
    // Spaces just past the limit on a stream, compressed to a few hundred
    // kilobytes.
    let bomb = deflate(&vec![b' '; kernova_pdf::MAX_STREAM_SIZE + 1024 * 1024]);
    let content = stream("/Filter /FlateDecode", &bomb);
    let error = import(&pages_pdf(1, content)).unwrap_err();
    assert!(matches!(error, PdfError::TooLarge(_)), "{error:?}");
}

#[test]
fn pages_past_the_limit_are_left_out() {
    let content = stream("", b"BT /F1 12 Tf 72 770 Td (Page) Tj ET");
    let imported = import(&pages_pdf(MAX_PAGES + 5, content)).unwrap();
    assert_eq!(texts(&imported).len(), MAX_PAGES);
    assert!(
        warned(&imported, &format!("{} 页", MAX_PAGES + 5)),
        "{:?}",
        imported.warnings
    );
}
