//! The fixture is a short bilingual document with a bold run, a 2x2 table
//! and a numbered list, saved by LibreOffice Writer with its MS Word 97 filter.

use kernova_format::{FileKind, Format, FormatError, export, import, open, save};
use std::io::{Cursor, Seek, SeekFrom, Write};
use std::path::Path;

const WORD: &[u8] = include_bytes!("fixtures/word97.doc");

#[test]
fn floating_pictures_round_trip_in_native_doc_and_docx() {
    use kernova_document::{
        Document, ImageData, InlineImage, Origin, PictureOffset, PicturePlacement,
        PictureReference, PictureWrap,
    };
    let mut doc = Document::new();
    let bytes = kernova_document::base64::decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==").unwrap();
    let start = doc.start();
    doc.edit(Origin::User, |tx| {
        let image = tx.add_image(ImageData::from_bytes(bytes).unwrap())?;
        let mut at = tx.insert_text(start, "图前")?;
        for mode in [
            PictureWrap::Square,
            PictureWrap::TopBottom,
            PictureWrap::Front,
            PictureWrap::Behind,
            PictureWrap::Tight,
            PictureWrap::Through,
        ] {
            let mut pos = PicturePlacement::on_page(48., 72., mode);
            if mode == PictureWrap::Behind {
                pos.horizontal = (PictureReference::Margin, PictureOffset::End);
                pos.vertical = (PictureReference::Paragraph, PictureOffset::Points(-12.));
                pos.distances = [6., 3., 8., 3.];
            }
            at = tx.insert_image(
                at,
                InlineImage {
                    image,
                    width: 18.,
                    height: 24.,
                    placement: Some(pos),
                },
            )?;
        }
        tx.insert_text(at, "图后")
    })
    .unwrap();
    let positions = |doc: &Document| {
        doc.paragraphs()
            .flat_map(|(_, p)| p.images().map(|(_, pic)| pic.placement))
            .collect::<Vec<_>>()
    };
    for format in [Format::Native, Format::Doc, Format::Docx] {
        let bytes = export(format, &doc).unwrap();
        let reopened = import(format, &bytes).unwrap();
        assert!(
            reopened.warnings.is_empty(),
            "{format:?} {:?}",
            reopened.warnings
        );
        let back = reopened.document;
        assert_eq!(positions(&back), positions(&doc), "{format:?}");
        assert_eq!(doc.plain_text(), back.plain_text());
        assert_eq!(back.images().len(), 1);
        if format == Format::Doc {
            let standard = standard_streams(bytes);
            let raw = import(format, &standard).unwrap();
            assert_eq!(
                positions(&raw.document),
                positions(&doc),
                "{:?}",
                raw.warnings
            );
            assert_eq!(raw.document.plain_text(), doc.plain_text());
            assert_eq!(raw.document.images().len(), 1);

            // Writer sets fBehindDocument only in the primary shape
            // properties, with unrelated flags in the tertiary table.
            // Clear the duplicate flag in the fourth SPA to exercise it.
            let mut ole = cfb::CompoundFile::open(Cursor::new(standard)).unwrap();
            {
                use std::io::Read;
                let mut word = ole.open_stream("/WordDocument").unwrap();
                word.seek(SeekFrom::Start(154 + 40 * 8)).unwrap();
                let mut offset = [0; 4];
                word.read_exact(&mut offset).unwrap();
                drop(word);
                let mut table = ole.open_stream("/1Table").unwrap();
                let spa = u64::from(u32::from_le_bytes(offset)) + 7 * 4 + 3 * 26;
                table.seek(SeekFrom::Start(spa + 20)).unwrap();
                table.write_all(&0x74u16.to_le_bytes()).unwrap();
            }
            let external = import(format, &ole.into_inner().into_inner()).unwrap();
            assert_eq!(positions(&external.document), positions(&doc));
        }
    }
}

#[test]
fn edited_outlines_stay_with_their_own_anchor_in_all_three_formats() {
    use kernova_document::{
        Document, IMAGE_CHAR, ImageData, InlineImage, Paragraph, PicturePlacement, PictureWrap,
        Run, RunProps, WrapPolygon, WrapSide,
    };
    let mut builder = Document::builder();
    let bytes = kernova_document::base64::decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==").unwrap();
    let image = builder.add_image(ImageData::from_bytes(bytes).unwrap());
    let mut paragraph = Paragraph::new();
    for (i, side) in [WrapSide::Left, WrapSide::Right, WrapSide::Largest]
        .into_iter()
        .enumerate()
    {
        let mut pos = PicturePlacement::on_page(72., 48. + 100. * i as f32, PictureWrap::Through);
        pos.side = side;
        let path =
            WrapPolygon::try_from(vec![(-12, 0), (21600, 0), (3600 + i as i32, 21600)]).unwrap();
        paragraph.push(Run::styled(
            IMAGE_CHAR.to_string(),
            RunProps {
                image: Some(Box::new(InlineImage {
                    image,
                    width: 144.,
                    height: 72.,
                    placement: Some(pos),
                })),
                wrap_polygon: Some(path.into()),
                ..Default::default()
            },
        ));
        paragraph.push(Run::new("图"));
    }
    builder.push(paragraph);
    let doc = builder.build();
    let paths = |doc: &Document| {
        doc.paragraphs()
            .flat_map(|(_, p)| {
                p.runs.iter().filter_map(|r| {
                    Some((
                        r.props.picture()?.placement?.side,
                        r.props.wrap_polygon.clone()?,
                    ))
                })
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(&doc).len(), 3);
    for format in [Format::Docx, Format::Doc, Format::Native] {
        let bytes = export(format, &doc).unwrap();
        let loaded = import(format, &bytes).unwrap().document;
        assert_eq!(paths(&loaded), paths(&doc), "{format:?}");
        if format == Format::Doc {
            let raw = import(format, &standard_streams(bytes)).unwrap().document;
            assert_eq!(paths(&raw), paths(&doc));
        }
    }
}

#[test]
fn floating_header_and_footer_pictures_use_their_own_word_drawing() {
    use kernova_document::{
        Document, IMAGE_CHAR, ImageData, InlineImage, Paragraph, PicturePlacement, PictureWrap,
        Run, RunProps, SectionId, StoryKind,
    };
    for with_body in [false, true] {
        let mut builder = Document::builder();
        let png = kernova_document::base64::decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==").unwrap();
        let image = builder.add_image(ImageData::from_bytes(png).unwrap());
        let picture = |label: &str, y| {
            Paragraph::with_text(label).with_run(Run::styled(
                IMAGE_CHAR.to_string(),
                RunProps {
                    image: Some(Box::new(InlineImage {
                        image,
                        placement: Some(PicturePlacement::on_page(48., y, PictureWrap::Behind)),
                        width: 90.,
                        height: 36.,
                    })),
                    ..Default::default()
                },
            ))
        };
        builder.last_section.headers.usual =
            Some(builder.add_story(StoryKind::Header, vec![picture("页眉", 18.)]));
        builder.last_section.footers.usual =
            Some(builder.add_story(StoryKind::Footer, vec![picture("页脚", 700.)]));
        builder.push(if with_body {
            picture("正文", 200.)
        } else {
            Paragraph::with_text("正文")
        });
        let doc = builder.build();
        for format in [Format::Doc, Format::Docx] {
            let mut bytes = export(format, &doc).unwrap();
            if format == Format::Doc {
                assert_eq!(import(format, &bytes).unwrap().document, doc);
                bytes = standard_streams(bytes);
            }
            let file = import(format, &bytes).unwrap();
            let read = file.document;
            assert_eq!(
                read.plain_text(),
                doc.plain_text(),
                "{format:?} {:?}",
                file.warnings
            );
            let section = read.section(SectionId::LAST).unwrap();
            for (story, y) in [(section.headers.usual, 18.), (section.footers.usual, 700.)] {
                let images = read
                    .story(story.unwrap())
                    .unwrap()
                    .iter()
                    .filter_map(|b| b.as_paragraph())
                    .flat_map(|p| p.images())
                    .map(|(_, pic)| pic.placement)
                    .collect::<Vec<_>>();
                assert_eq!(
                    images,
                    [Some(PicturePlacement::on_page(48., y, PictureWrap::Behind))],
                    "{format:?} {:?}",
                    file.warnings
                );
            }
        }
    }
}

#[test]
fn reordering_doc97_shapes_does_not_move_their_text_anchors() {
    use kernova_document::{
        Document, ImageData, InlineImage, Origin, PicturePlacement, PictureWrap,
    };
    let mut doc = Document::new();
    let start = doc.start();
    let bytes=kernova_document::base64::decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAAAAAA6fptVAAAACklEQVR4nGNgAAAAAgABSK+kcQAAAABJRU5ErkJggg==").unwrap();
    doc.edit(Origin::User, |tx| {
        let image = tx.add_image(ImageData::from_bytes(bytes).unwrap())?;
        let mut at = start;
        for (i, layer) in [30, 10, 20].into_iter().enumerate() {
            at = tx.insert_text(at, "图")?;
            let mut pos = PicturePlacement::on_page(100., 100., PictureWrap::Front);
            pos.layer = layer;
            at = tx.insert_image(
                at,
                InlineImage {
                    image,
                    width: 90. + i as f32,
                    height: 72.,
                    placement: Some(pos),
                },
            )?;
        }
        Ok(())
    })
    .unwrap();
    let bytes = standard_streams(export(Format::Doc, &doc).unwrap());
    let raw = import(Format::Doc, &bytes).unwrap().document;
    assert_eq!(doc.plain_text(), raw.plain_text());
    let mut views = raw
        .paragraphs()
        .flat_map(|(_, p)| p.images().map(|(_, pic)| pic))
        .collect::<Vec<_>>();
    assert_eq!(
        views.iter().map(|p| p.width).collect::<Vec<_>>(),
        [90., 91., 92.]
    );
    views.sort_by_key(|p| p.placement.unwrap().layer);
    assert_eq!(
        views.iter().map(|p| p.width).collect::<Vec<_>>(),
        [91., 92., 90.]
    );
}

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
            image: Some(Box::new(InlineImage {
                placement: None,
                image,
                width: 65.,
                height: 42.,
            })),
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
                image: Some(Box::new(InlineImage {
                    placement: None,
                    image: id,
                    width: 60.,
                    height: 40.,
                })),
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

#[test]
fn office_lists_and_character_geometry_do_not_rely_on_private_streams() {
    use kernova_document::{Document, ListDef, ListLevel, ListRef, NumberFormat, Paragraph};
    let mut b = Document::builder();
    let mut def = ListDef::ordered(3);
    def.levels.insert(
        0,
        ListLevel {
            start: 3,
            text: "第%1章".into(),
            format: Some(NumberFormat::ChineseCounting),
        },
    );
    def.levels.insert(
        1,
        ListLevel {
            start: 2,
            text: "%1.%2）".into(),
            format: Some(NumberFormat::UpperRoman),
        },
    );
    let list = b.add_list(def);
    for (text, level) in [
        ("第一节", 0),
        ("压缩部分", 1),
        ("下一节", 0),
        ("展开部分", 1),
    ] {
        let mut p = Paragraph::with_text(text).with_list(ListRef { list, level });
        if level == 1 {
            let t = p.runs[0].props.typography_mut();
            t.width = Some(if text == "压缩部分" { 50 } else { 180 });
            t.spacing_twips = 41;
            t.rise_half_points = -7;
        }
        b.push(p);
    }
    let doc = b.build();
    for format in [Format::Doc, Format::Docx] {
        let mut bytes = export(format, &doc).unwrap();
        if format == Format::Doc {
            bytes = standard_streams(bytes);
        }
        if let Some(dir) = std::env::var_os("KERNOVA_TEST_NUMBERING") {
            let path = std::path::PathBuf::from(dir).join(if format == Format::Doc {
                "list.doc"
            } else {
                "list.docx"
            });
            std::fs::File::create_new(path)
                .unwrap()
                .write_all(&bytes)
                .unwrap();
        }
        let read = import(format, &bytes).unwrap().document;
        let paras: Vec<_> = read.paragraphs().map(|(_, p)| p).collect();
        assert_eq!(paras.len(), 4, "{format:?}");
        let first = paras[0].list.unwrap();
        let def = read.list(first.list).unwrap();
        assert_eq!(def.level(0).text, "第%1章", "{format:?}");
        assert_eq!(def.level(0).start, 3);
        assert_eq!(def.level(0).format, Some(NumberFormat::ChineseCounting));
        assert_eq!(def.level(1).text, "%1.%2）");
        assert_eq!(def.level(1).start, 2);
        for (n, width) in [(1, 50), (3, 180)] {
            assert_eq!(paras[n].list, Some(ListRef { level: 1, ..first }));
            let t = paras[n].runs[0].props.typography.as_ref().unwrap();
            assert_eq!(t.width, Some(width), "{format:?}");
            assert_eq!((t.spacing_twips, t.rise_half_points), (41, -7));
        }
    }
}
