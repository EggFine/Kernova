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
    assert_eq!(export(Format::Doc, &imported.document).unwrap(), WORD);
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
    assert!(format.can_save());
    save(&path, format, &read.document).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), WORD);
    for output in [Format::Markdown, Format::Docx, Format::Native] {
        assert!(matches!(
            save(&path, output, &read.document),
            Err(FormatError::WrongDocTarget)
        ));
    }
    assert!(matches!(
        kernova_format::save_pdf(&path, b"%PDF-".to_vec()),
        Err(FormatError::WrongDocTarget)
    ));
    #[cfg(unix)]
    {
        let link = path.with_extension("docx");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(matches!(
            save(&link, Format::Docx, &read.document),
            Err(FormatError::WrongDocTarget)
        ));
        std::fs::remove_file(&link).unwrap();
        std::fs::write(&link, b"old").unwrap();
        let alias = path.with_extension("other.doc");
        std::os::unix::fs::symlink(&link, &alias).unwrap();
        assert!(matches!(
            save(&alias, Format::Doc, &read.document),
            Err(FormatError::WrongDocTarget)
        ));
        assert_eq!(std::fs::read(&link).unwrap(), b"old");
        std::fs::remove_file(alias).unwrap();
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

// Test the actual MS-DOC streams separately from Kernova's optional layout
// properties. A reader unaware of those properties must see the same text.
fn standard_streams(bytes: Vec<u8>) -> Vec<u8> {
    let mut ole = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    assert!(ole.is_stream("/WordDocument") && ole.is_stream("/1Table"));
    ole.remove_stream("/KernovaLayout1").unwrap();
    ole.into_inner().into_inner()
}

#[test]
fn doc97_new_edited_and_external_saves() {
    use kernova_document::{Document, Origin};
    let blank = export(Format::Doc, &Document::new()).unwrap();
    assert!(
        import(Format::Doc, &blank)
            .unwrap()
            .document
            .plain_text()
            .is_empty()
    );
    let mut doc = import(Format::Doc, WORD).unwrap().document;
    let start = doc.start();
    doc.edit(Origin::User, |tx| tx.insert_text(start, "更新📝 "))
        .unwrap();
    let bytes = export(Format::Doc, &doc).unwrap();
    assert_eq!(Format::sniff(&bytes), Some(Format::Doc));
    assert_ne!(bytes, WORD);
    let edited = import(Format::Doc, &bytes).unwrap().document;
    assert_eq!(edited, doc);
    let raw = import(Format::Doc, &standard_streams(bytes.clone()))
        .unwrap()
        .document;
    assert_eq!(raw.plain_text(), doc.plain_text());
    assert_eq!(raw.tables().len(), 1);
    assert_eq!(raw.lists().len(), 1);
    assert!(raw.paragraphs().any(|(_, p)| {
        p.runs
            .iter()
            .any(|r| r.text == "第一项" && r.props.bold == Some(true))
    }));
    // Another application changes the Unicode text but leaves other streams.
    let mut ole = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    {
        let mut main = ole.open_stream("/WordDocument").unwrap();
        main.seek(SeekFrom::Start(24)).unwrap();
        let mut pos = [0; 4];
        std::io::Read::read_exact(&mut main, &mut pos).unwrap();
        main.seek(SeekFrom::Start(u32::from_le_bytes(pos).into()))
            .unwrap();
        main.write_all(&('刷' as u16).to_le_bytes()).unwrap();
    }
    let external = ole.into_inner().into_inner();
    let latest = import(Format::Doc, &external).unwrap().document;
    assert!(latest.plain_text().starts_with("刷新📝 "));
    assert!(!latest.plain_text().contains("更新📝"));
}

#[test]
fn doc97_unicode_many_formatting_pages_and_pictures() {
    use kernova_document::{
        Document, IMAGE_CHAR, ImageData, InlineImage, Paragraph, Run, RunProps, StoryKind,
        TextColumns,
    };
    let mut builder = Document::builder();
    builder.last_section.columns = Some(TextColumns {
        count: 2,
        gap: 22.5,
    });
    let header = builder.add_story(StoryKind::Header, vec![Paragraph::with_text("测试页眉")]);
    builder.last_section.headers.usual = Some(header);
    for i in 0..120 {
        builder.push(
            Paragraph::with_text(format!("第{i}段 ")).with_run(Run::styled(
                "édition • 文本 🖋",
                RunProps {
                    bold: Some(i % 2 == 1),
                    italic: Some(i % 3 == 0),
                    font_size: Some(10.5),
                    ..Default::default()
                },
            )),
        );
    }
    let bytes = include_bytes!("../../../assets/kernova.ico");
    let size = u32::from_le_bytes(bytes[14..18].try_into().unwrap()) as usize;
    let offset = u32::from_le_bytes(bytes[18..22].try_into().unwrap()) as usize;
    let png = &bytes[offset..offset + size];
    let image = builder.add_image(ImageData::from_bytes(png).unwrap());
    let run = Run::styled(
        IMAGE_CHAR.to_string(),
        RunProps {
            image: Some(InlineImage {
                image,
                width: 65.,
                height: 42.,
            }),
            ..Default::default()
        },
    );
    builder.push(Paragraph::new().with_run(run));
    let doc = builder.build();
    let bytes = export(Format::Doc, &doc).unwrap();
    assert_eq!(import(Format::Doc, &bytes).unwrap().document, doc);
    let raw = import(Format::Doc, &standard_streams(bytes))
        .unwrap()
        .document;
    assert_eq!(raw.plain_text(), doc.plain_text());
    assert_eq!(raw.stories().count(), 1);
    assert_eq!(raw.images().values().next().unwrap().bytes.as_ref(), png);
    assert_eq!(
        raw.section(kernova_document::SectionId::LAST)
            .unwrap()
            .columns
            .unwrap()
            .count,
        2
    );
}

#[test]
fn doc97_comment_anchors_and_tracked_text_survive_in_standard_streams() {
    use kernova_document::{Comment, Document, Moment, Paragraph, Run, RunProps, Stamp, View};
    let stamp = Stamp::new("Qin", Moment::new(1_735_689_600, 0));
    let mut builder = Document::builder();
    let note = builder.add_comment(
        Comment::new(stamp.clone()),
        vec![Paragraph::with_text("校对说明")],
    );
    let mut marked = RunProps::default();
    marked.comments.insert(note);
    builder.push(
        Paragraph::with_text("前缀")
            .with_run(Run::styled("记号", marked))
            .with_run(Run::new("后缀")),
    );
    let mut added = RunProps::default();
    added
        .tracked
        .change(|tr| tr.inserted = Some(stamp.clone().into()));
    let mut gone = RunProps::default();
    gone.tracked
        .change(|tr| tr.deleted = Some(stamp.clone().into()));
    builder.push(
        Paragraph::with_text("内容")
            .with_run(Run::styled("甲", added))
            .with_run(Run::styled("乙", gone)),
    );
    let doc = builder.build();
    let bytes = export(Format::Doc, &doc).unwrap();
    assert_eq!(import(Format::Doc, &bytes).unwrap().document, doc);
    let restored = import(Format::Doc, &standard_streams(bytes))
        .unwrap()
        .document;
    assert_eq!(restored.comments().len(), 1);
    assert_eq!(restored.tracked_changes().len(), 2);
    let first = restored.paragraphs().next().unwrap().1;
    let (id, range) = first.comment_ranges().pop().unwrap();
    assert_eq!(&first.text()[range], "记号");
    assert_eq!(
        restored.story(id).unwrap()[0]
            .as_paragraph()
            .unwrap()
            .text(),
        "校对说明"
    );
    assert_eq!(
        restored.shown(View::Final).plain_text(),
        "前缀记号后缀\n内容甲"
    );
}

#[test]
fn doc97_static_bmp_gif_and_webp_become_lossless_inline_png() {
    use image::{DynamicImage, ImageFormat as Codec, Rgba, RgbaImage};
    use kernova_document::{
        Document, IMAGE_CHAR, ImageData, ImageFormat, InlineImage, Paragraph, Run, RunProps,
    };
    let image = DynamicImage::ImageRgba8(RgbaImage::from_pixel(3, 2, Rgba([84, 184, 173, 255])));
    let mut builder = Document::builder();
    for kind in [Codec::Bmp, Codec::Gif, Codec::WebP] {
        let mut buf = Cursor::new(Vec::new());
        image.write_to(&mut buf, kind).unwrap();
        let id = builder.add_image(ImageData::from_bytes(buf.into_inner()).unwrap());
        builder.push(Paragraph::with_text("图").with_run(Run::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(InlineImage {
                    image: id,
                    width: 60.,
                    height: 40.,
                }),
                ..Default::default()
            },
        )));
    }
    let doc = builder.build();
    let saved = export(Format::Doc, &doc).unwrap();
    assert!(doc.images().values().all(|p| p.format != ImageFormat::Png));
    let reopened = import(Format::Doc, &saved).unwrap().document;
    assert_eq!(reopened.images().len(), 3);
    for picture in reopened.images().values() {
        assert_eq!(picture.format, ImageFormat::Png);
        assert_eq!(
            image::load_from_memory(&picture.bytes).unwrap().to_rgba8(),
            image.to_rgba8()
        );
    }
    let mut bytes = Vec::new();
    {
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut bytes);
        for _ in 0..2 {
            encoder
                .encode_frame(image::Frame::new(image.to_rgba8()))
                .unwrap();
        }
    }
    let mut animated = doc.clone();
    let gif = doc
        .images()
        .iter()
        .find(|(_, p)| p.format == ImageFormat::Gif)
        .unwrap()
        .0;
    animated.set_image_bytes(*gif, bytes);
    assert!(matches!(
        export(Format::Doc, &animated),
        Err(FormatError::WriteDoc(_))
    ));
}

#[test]
fn doc97_footnotes_and_endnotes_follow_their_marks_across_edits() {
    use kernova_document::{Document, Origin};
    use kernova_ooxml::edit::Editor;
    let base = export(Format::Docx, &Document::default()).unwrap();
    let mut editor = Editor::open(&base).unwrap();
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let mut body = String::new();
    for (name, text) in [("footnote", "脚注文字"), ("endnote", "尾注文字")] {
        let part = editor.add(
            &format!("word/{name}s.xml"),
            &format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{name}s+xml"),
            format!(r#"<w:{name}s xmlns:w="{w}"><w:{name} w:id="2"><w:p><w:r><w:{name}Ref/></w:r><w:r><w:t>{text}</w:t></w:r></w:p></w:{name}></w:{name}s>"#).into_bytes()
        ).unwrap();
        editor
            .relate(
                "word/document.xml",
                &format!(
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/{name}s"
                ),
                &part,
                false,
            )
            .unwrap();
        body.push_str(&format!(r#"<w:p><w:r><w:t>甲</w:t></w:r><w:r><w:{name}Reference w:id="2"/></w:r><w:r><w:t>乙</w:t></w:r></w:p>"#));
    }
    editor
        .put(
            "word/document.xml",
            format!(r#"<w:document xmlns:w="{w}"><w:body>{body}</w:body></w:document>"#)
                .into_bytes(),
        )
        .unwrap();
    let source = import(Format::Docx, &editor.finish().unwrap().bytes)
        .unwrap()
        .document;
    let mut doc = import(Format::Doc, &export(Format::Doc, &source).unwrap())
        .unwrap()
        .document;
    let at = doc.start();
    doc.edit(Origin::User, |tx| tx.insert_text(at, "序言"))
        .unwrap();
    let saved = export(Format::Doc, &doc).unwrap();
    let read = import(Format::Doc, &saved).unwrap().document;
    assert_eq!(read.plain_text(), "序言甲\u{fffc}乙\n甲\u{fffc}乙");
    let docx = export(Format::Docx, &read).unwrap();
    let mut editor = Editor::open(&docx).unwrap();
    for (name, text) in [("footnotes", "脚注文字"), ("endnotes", "尾注文字")] {
        let notes = editor.read(&format!("word/{name}.xml")).unwrap().unwrap();
        assert!(String::from_utf8(notes).unwrap().contains(text));
    }
    // The footnote story is still there, but the reference PLC is missing.
    let mut file = cfb::CompoundFile::open(Cursor::new(saved)).unwrap();
    {
        let mut word = file.open_stream("WordDocument").unwrap();
        word.seek(SeekFrom::Start(154 + 2 * 8 + 4)).unwrap();
        word.write_all(&0u32.to_le_bytes()).unwrap();
    }
    let damaged = file.into_inner().into_inner();
    let read = import(Format::Doc, &damaged).unwrap();
    assert!(read.warnings.iter().any(|w| w.contains("脚注")));
}

#[test]
fn doc97_unrepresentable_edits_never_truncate_the_existing_file() {
    use kernova_document::{Document, Paragraph, StoryKind};
    let path = std::env::temp_dir().join(format!("kernova-safety-{}.doc", std::process::id()));
    std::fs::write(&path, WORD).unwrap();
    let mut builder = Document::builder();
    builder.add_story(StoryKind::Footnote, vec![Paragraph::with_text("脚注")]);
    builder.push(Paragraph::with_text("正文"));
    assert!(matches!(
        save(&path, Format::Doc, &builder.build()),
        Err(FormatError::WriteDoc(_))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), WORD);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn doc97_equal_length_edit_keeps_the_original_table_stream_and_formatting() {
    use kernova_document::{Origin, Position, Range};
    use std::io::Read;
    let mut doc = import(Format::Doc, WORD).unwrap().document;
    let (id, p) = doc
        .paragraphs()
        .find(|(_, p)| p.text() == "文末。")
        .unwrap();
    let start = Position::new(id, 0);
    let end = Position::new(id, p.len());
    doc.edit(Origin::User, |tx| {
        tx.delete(Range::new(start, end))?;
        tx.insert_text(start, "完结。")
    })
    .unwrap();
    let bytes = export(Format::Doc, &doc).unwrap();
    assert_eq!(import(Format::Doc, &bytes).unwrap().document, doc);
    let table = |data: &[u8]| {
        let mut file = cfb::CompoundFile::open(Cursor::new(data)).unwrap();
        let mut buffer = Vec::new();
        file.open_stream("/1Table")
            .unwrap()
            .read_to_end(&mut buffer)
            .unwrap();
        buffer
    };
    assert_eq!(table(&bytes), table(WORD));
}
