use kernova_document::{
    DocumentBuilder, Paragraph, Run, RunProps, Watermark,
    scholar::{Content, NoteSpan},
};
use kernova_docx::{export, import};

#[test]
fn native_math_notes_citation_ruby_and_paper_survive_repeated_docx_writes() {
    let mut b = DocumentBuilder::default();
    b.settings.paper.background = Some(0xfff8e8);
    b.settings.paper.border = Some(0x007c80);
    b.settings.paper.watermark = Some(Watermark::Draft);
    let mut p = Paragraph::new();
    let mut props = RunProps::default();
    let t = props.typography_mut();
    t.width = Some(120);
    t.spacing_twips = 15;
    t.rise_half_points = -3;
    t.ruby = Some("hàn".into());
    p.push(Run::styled("汉", props));
    let content = [
        Content::Fraction {
            top: "x+1".into(),
            bottom: "2".into(),
        },
        Content::Power {
            base: "a".into(),
            exponent: "3".into(),
        },
        Content::Radical("x".into()),
        Content::Note {
            end: false,
            spans: NoteSpan::parse("出处 **标题** *副标题*"),
        },
        Content::Note {
            end: true,
            spans: NoteSpan::parse("参见 __附录__"),
        },
        Content::Reference {
            title: "自然科学".into(),
            author: "李晨".into(),
            year: "2026".into(),
        },
    ];
    for item in &content {
        let mut props = RunProps::default();
        props.typography_mut().content = Some(item.clone());
        p.push(Run::styled(item.label(1), props));
    }
    b.paragraphs.push(p);
    let mut doc = b.build();
    let paper = doc.settings().paper;
    for _ in 0..3 {
        doc = import(&export(&doc).unwrap()).unwrap().document;
        let actual: Vec<_> = doc
            .paragraphs()
            .flat_map(|(_, p)| p.runs.iter())
            .filter_map(|r| r.props.content().cloned())
            .collect();
        assert_eq!(actual, content);
        assert_eq!(doc.settings().paper, paper);
        assert!(
            import(&export(&doc).unwrap())
                .unwrap()
                .warnings
                .iter()
                .all(|s| !s.contains("页面边框"))
        );
        let run = &doc.paragraphs().next().unwrap().1.runs[0];
        assert_eq!(
            run.props.typography.as_ref().unwrap().ruby.as_deref(),
            Some("hàn")
        );
    }
}

#[test]
fn new_semantic_runs_in_an_existing_docx_keep_their_parts() {
    use kernova_document::{Document, Origin};
    let mut doc = import(&export(&Document::new()).unwrap()).unwrap().document;
    let mut expected = vec![];
    for n in 1..=2 {
        let mut additions = vec![
            Content::Fraction {
                top: format!("x+{n}"),
                bottom: "2".into(),
            },
            Content::Reference {
                author: "林".into(),
                title: format!("研究{n}"),
                year: "2026".into(),
            },
            Content::Note {
                end: false,
                spans: NoteSpan::parse(&format!("注释 **重点{n}**")),
            },
            Content::Note {
                end: true,
                spans: NoteSpan::parse(&format!("附录 *内容{n}*")),
            },
        ];
        doc.edit(Origin::User, |tx| {
            let mut at = tx.doc().end();
            for item in &additions {
                let mut props = RunProps::default();
                props.typography_mut().content = Some(item.clone());
                at = tx.insert_text(at, " ")?;
                at = tx.insert_text_with(at, &item.label(n), props)?;
            }
            Ok(())
        })
        .unwrap();
        expected.append(&mut additions);
        let bytes = kernova_docx::export_source(&doc).unwrap().unwrap().0.bytes;
        doc = import(&bytes).unwrap().document;
        let actual: Vec<_> = doc
            .paragraphs()
            .flat_map(|(_, p)| &p.runs)
            .filter_map(|r| r.props.content().cloned())
            .collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn changing_then_removing_paper_preserves_existing_headers() {
    use kernova_document::{Document, Origin, PageEdge, PageKind, SectionId};
    for has_header in [false, true] {
        let mut doc = Document::new();
        if has_header {
            doc.edit(Origin::User, |tx| {
                tx.add_page_story(
                    SectionId::LAST,
                    PageEdge::Header,
                    PageKind::Usual,
                    vec![Paragraph::with_text("章节页眉")],
                )?;
                Ok(())
            })
            .unwrap();
        }
        doc = import(&export(&doc).unwrap()).unwrap().document;
        for mark in [Some(Watermark::Draft), Some(Watermark::Sample), None] {
            doc.edit(Origin::User, |tx| {
                tx.update_settings(|s| {
                    s.paper.watermark = mark;
                    s.paper.background = mark.map(|_| 0xfefefe);
                    s.paper.border = mark.map(|_| 0x00867a);
                })
            })
            .unwrap();
            let expected = doc.settings().paper;
            let bytes = kernova_docx::export_source(&doc).unwrap().unwrap().0.bytes;
            doc = import(&bytes).unwrap().document;
            assert_eq!(doc.settings().paper, expected);
            let story = doc
                .section(SectionId::LAST)
                .unwrap()
                .stories(PageEdge::Header)
                .get(PageKind::Usual);
            assert_eq!(story.is_some(), has_header);
            if let Some(story) = story {
                assert_eq!(
                    doc.story(story).unwrap()[0].as_paragraph().unwrap().runs[0].text,
                    "章节页眉"
                );
            }
        }
    }
}

#[test]
fn changing_guide_and_spacing_preserves_base_text_and_font() {
    use kernova_document::{Origin, Range};
    let mut b = DocumentBuilder::default();
    b.paragraphs.push(Paragraph::with_text("音"));
    let mut doc = import(&export(&b.build()).unwrap()).unwrap().document;
    for guide in [Some("yīn"), Some("yin"), None] {
        doc.edit(Origin::User, |tx| {
            tx.format_text(Range::new(tx.doc().start(), tx.doc().end()), |p| {
                p.bold = Some(true);
                let t = p.typography_mut();
                t.spacing_twips = 30;
                t.width = Some(115);
                t.rise_half_points = 4;
                t.ruby = guide.map(str::to_owned);
            })
        })
        .unwrap();
        let bytes = kernova_docx::export_source(&doc).unwrap().unwrap().0.bytes;
        doc = import(&bytes).unwrap().document;
        assert_eq!(doc.plain_text(), "音");
        let run = &doc.paragraphs().next().unwrap().1.runs[0];
        let props = run.props.typography.as_ref().unwrap();
        assert_eq!(props.ruby.as_deref(), guide);
        assert_eq!(props.spacing_twips, 30);
        assert_eq!(props.width, Some(115));
        assert_eq!(props.rise_half_points, 4);
        assert_eq!(run.props.bold, Some(true));
    }
}

#[test]
fn updating_an_imported_note_changes_just_its_text() {
    use kernova_document::{Origin, Range};
    for end in [false, true] {
        let mut b = DocumentBuilder::default();
        let mut props = RunProps::default();
        props.typography_mut().content = Some(Content::Note {
            end,
            spans: NoteSpan::parse("旧文"),
        });
        b.paragraphs
            .push(Paragraph::new().with_run(Run::styled("1", props)));
        let mut doc = import(&export(&b.build()).unwrap()).unwrap().document;
        for text in ["新文 **重点**", "*再改* __下划线__"] {
            let next = Content::Note {
                end,
                spans: NoteSpan::parse(text),
            };
            doc.edit(Origin::User, |tx| {
                tx.format_text(Range::new(tx.doc().start(), tx.doc().end()), |p| {
                    p.typography_mut().content = Some(next.clone())
                })
            })
            .unwrap();
            let bytes = kernova_docx::export_source(&doc).unwrap().unwrap().0.bytes;
            doc = import(&bytes).unwrap().document;
            assert_eq!(
                doc.paragraphs().next().unwrap().1.runs[0].props.content(),
                Some(&next)
            );
        }
    }
}

#[test]
fn editable_nested_equations_keep_office_math_structure_and_order() {
    use kernova_document::scholar::Equation;
    use std::io::Read;
    let contents = [
        r"\frac{\sqrt{x_1^2+y_2^2}}{n}",
        r"\sum_{i=1}^{n}{x_i}+\int_0^1{\frac{dx}{y}}",
        r"\begin{bmatrix}1&2\\x_1&\sqrt{y}\end{bmatrix}",
        r"\begin{pmatrix}p&q\\r&s\end{pmatrix}",
    ]
    .map(|tex| Equation::parse(tex).unwrap().content());
    let mut b = DocumentBuilder::default();
    for item in &contents {
        let mut props = RunProps::default();
        props.typography_mut().content = Some(item.clone());
        b.push(Paragraph::new().with_run(Run::styled(item.label(0), props)));
    }
    let mut doc = b.build();
    for _ in 0..3 {
        let bytes = export(&doc).unwrap();
        let mut file = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        file.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert_eq!(xml.matches("<m:nary>").count(), 2);
        assert_eq!(xml.matches("<m:mr>").count(), 4);
        assert!(xml.contains("<m:sSubSup>"));
        assert!(xml.contains("<m:rad>"));
        assert!(!xml.contains("\\begin"));
        doc = import(&bytes).unwrap().document;
        let actual: Vec<_> = doc
            .paragraphs()
            .flat_map(|(_, p)| &p.runs)
            .filter_map(|r| r.props.content().cloned())
            .collect();
        assert_eq!(actual, contents);
    }
}

#[test]
fn native_figures_remain_editable_after_source_edits() {
    use kernova_document::{
        Document, InlineImage, Origin, PicturePlacement, PictureWrap, Position, Range,
        figure::{Figure, Geometry, Plot},
    };
    let mut doc = Document::new();
    let start = doc.start();
    let original = Figure::shape(Geometry::Rounded, "A&B\n测试 <1>".into());
    let (at, _) = doc
        .edit(Origin::User, |tx| {
            let image = tx.add_image(original.picture(140., 80.).unwrap())?;
            tx.insert_image(
                start,
                InlineImage {
                    image,
                    width: 140.,
                    height: 80.,
                    placement: Some(PicturePlacement::on_page(80., 80., PictureWrap::Front)),
                },
            )
        })
        .unwrap();
    let mut doc = import(&export(&doc).unwrap()).unwrap().document;
    let figures = |doc: &Document| {
        doc.paragraphs()
            .flat_map(|(_, p)| &p.runs)
            .filter_map(|r| {
                doc.image(r.props.image.as_ref()?.image)?
                    .figure
                    .as_deref()
                    .cloned()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(figures(&doc), vec![original]);
    let changed = Figure::shape(Geometry::Ellipse, "新文本".into());
    let mut expected = vec![changed.clone()];
    let first = doc.start();
    let end = Position::new(first.block, at.offset);
    doc.edit(Origin::User, |tx| {
        let id = tx.add_image(changed.picture(140., 80.).unwrap())?;
        tx.format_text(Range::new(first, end), |r| {
            r.image.as_mut().unwrap().image = id
        })?;
        let mut at = end;
        for kind in [Plot::Columns, Plot::Line, Plot::Pie] {
            let chart = Figure::Chart {
                kind,
                title: "产量".into(),
                values: vec![("周一".into(), 1.25), ("周二".into(), 2.)],
            };
            let image = tx.add_image(chart.picture(250., 120.).unwrap())?;
            at = tx.insert_image(
                at,
                InlineImage {
                    image,
                    width: 250.,
                    height: 120.,
                    placement: None,
                },
            )?;
            expected.push(chart);
        }
        Ok(at)
    })
    .unwrap();
    for _ in 0..2 {
        let bytes = export(&doc).unwrap();
        doc = import(&bytes).unwrap().document;
        assert_eq!(figures(&doc), expected);
        let p = doc.start();
        doc.edit(Origin::User, |tx| tx.insert_text(p, "图"))
            .unwrap();
    }
}
