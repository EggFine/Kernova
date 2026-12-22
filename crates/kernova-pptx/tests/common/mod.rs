//! Helpers shared by the integration tests.

#![allow(dead_code)]

use kernova_slides::{
    Alignment, Bullet, Color, Crop, Dash, Frame, Geometry, ImageData, Layout, LineEndKind,
    Metadata, Outline, Picture, Placeholder, PlaceholderKind, Presentation, RunFormat, Shape,
    ShapeId, ShapeKind, Slide, SlideId, SlideSize, Spacing, Table, TextBody, TextParagraph,
    TextRun, VerticalAlign, VerticalAnchor,
};
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;

pub const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
pub const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// A line of text in a colour of its own.
fn colored(text: &str, color: Color) -> TextBody {
    let mut body = TextBody::from_text(text);
    for run in body.paragraphs.iter_mut().flat_map(|p| &mut p.runs) {
        run.format.color = Some(color);
    }
    body
}

/// Builds a ZIP package from part names and contents.
pub fn package(parts: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in parts {
        zip.start_file(*name, options).unwrap();
        zip.write_all(content).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The parts of a package, by name.
pub fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut parts = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).unwrap();
        let mut content = Vec::new();
        file.read_to_end(&mut content).unwrap();
        parts.push((file.name().unwrap().into_owned(), content));
    }
    parts
}

pub fn part(bytes: &[u8], name: &str) -> Option<String> {
    unzip(bytes)
        .into_iter()
        .find(|(part, _)| part == name)
        .map(|(_, content)| String::from_utf8(content).unwrap())
}

/// A real 4 × 2 PNG (red), with its pixels.
pub fn png() -> Vec<u8> {
    // Made with Python's zlib; small enough to keep inline.
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xF0,
        0xCA, 0xEA, 0x34, 0x00, 0x00, 0x00, 0x10, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63, 0xF8,
        0xCF, 0xC0, 0x00, 0x47, 0x0C, 0xC8, 0x1C, 0x00, 0x6F, 0xAA, 0x07, 0xF9, 0x68, 0xDD, 0xAF,
        0xA7, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ]
}

pub fn geometry(name: &str, frame: Frame, geometry: Geometry) -> Shape {
    Shape::new(ShapeId(0), name, frame, ShapeKind::Geometry(geometry))
}

pub fn placeholder(kind: PlaceholderKind, index: u32, frame: Frame, text: TextBody) -> Shape {
    let mut shape = geometry(
        "Placeholder",
        frame,
        Geometry {
            text,
            ..Geometry::default()
        },
    );
    shape.placeholder = Some(Placeholder { kind, index });
    shape
}

pub fn run(text: &str, format: RunFormat) -> TextRun {
    TextRun::with_format(text, format)
}

/// A presentation using every feature the exporter writes. Values are
/// those PPTX keeps exactly, so the round trip gives it back unchanged.
pub fn full_presentation() -> Presentation {
    let mut builder = Presentation::builder();
    builder.meta = Metadata {
        title: Some("年度报告 <Draft> & \"Notes\"".into()),
        author: Some("张三".into()),
        subject: Some("Subject".into()),
        keywords: Some("pptx, 测试".into()),
        description: Some("A description\nover two lines".into()),
    };
    builder.slide_size = SlideSize::WIDESCREEN;
    let image = builder.add_image(ImageData::from_bytes(png()).unwrap());

    // 1. A title slide with formatted text and notes.
    let mut slide = Slide::new(SlideId(0), Layout::Title);
    slide.notes = "第一行备注\n\tSecond line".into();
    slide.shapes.push(placeholder(
        PlaceholderKind::CenterTitle,
        0,
        Frame::new(1_524_000, 1_122_363, 9_144_000, 2_387_600),
        TextBody {
            paragraphs: vec![TextParagraph {
                runs: vec![
                    run(
                        "季度",
                        RunFormat {
                            bold: Some(true),
                            size: Some(54.0),
                            color: Some(Color::rgb(0xC0, 0x10, 0x20)),
                            font: Some("Arial".into()),
                            font_east_asian: Some("黑体".into()),
                            ..RunFormat::default()
                        },
                    ),
                    run(
                        "报告\n第二行",
                        RunFormat {
                            italic: Some(true),
                            underline: Some(true),
                            strike: Some(false),
                            ..RunFormat::default()
                        },
                    ),
                ],
                alignment: Some(Alignment::Center),
                ..TextParagraph::default()
            }],
            anchor: Some(VerticalAnchor::Bottom),
            wrap: true,
        },
    ));
    slide.shapes.push(placeholder(
        PlaceholderKind::Subtitle,
        1,
        Frame::new(1_524_000, 3_602_038, 9_144_000, 1_655_762),
        TextBody::from_text("副标题 & <subtitle>"),
    ));
    builder.push(slide);

    // 2. Bullets, numbering, spacing, links and fields.
    let mut slide = Slide::new(SlideId(0), Layout::TitleAndContent);
    slide.shapes.push(placeholder(
        PlaceholderKind::Title,
        0,
        Frame::new(838_200, 365_125, 10_515_600, 1_325_563),
        TextBody::from_text("议程"),
    ));
    slide.shapes.push(placeholder(
        PlaceholderKind::Object,
        1,
        Frame::new(838_200, 1_825_625, 10_515_600, 4_351_338),
        TextBody {
            paragraphs: vec![
                TextParagraph::plain("First"),
                TextParagraph {
                    level: 1,
                    bullet: Some(Bullet::Char {
                        char: "§".into(),
                        font: Some("Wingdings".into()),
                    }),
                    line_spacing: Some(Spacing::Lines(1.5)),
                    space_before: Some(Spacing::Points(6.0)),
                    space_after: Some(Spacing::Points(3.5)),
                    ..TextParagraph::plain("Nested")
                },
                TextParagraph {
                    level: 2,
                    bullet: Some(Bullet::Numbered {
                        scheme: "ea1ChsPeriod".into(),
                        start: 3,
                    }),
                    ..TextParagraph::plain("第三")
                },
                TextParagraph {
                    bullet: Some(Bullet::None),
                    runs: vec![
                        run("See ", RunFormat::default()),
                        run(
                            "the site",
                            RunFormat {
                                link: Some("https://example.com/路径?q=1&r=2".into()),
                                ..RunFormat::default()
                            },
                        ),
                        run(
                            "2",
                            RunFormat {
                                vertical_align: Some(VerticalAlign::Superscript),
                                ..RunFormat::default()
                            },
                        ),
                    ],
                    ..TextParagraph::default()
                },
                TextParagraph::default(),
                TextParagraph {
                    runs: vec![
                        run("Page ", RunFormat::default()),
                        TextRun {
                            text: "2".into(),
                            format: RunFormat::default(),
                            field: Some("slidenum".into()),
                        },
                    ],
                    alignment: Some(Alignment::Right),
                    ..TextParagraph::default()
                },
            ],
            ..TextBody::default()
        },
    ));
    builder.push(slide);

    // 3. Shapes, a picture and a table, on a coloured, hidden slide.
    let mut slide = Slide::new(SlideId(0), Layout::Blank);
    slide.background = Some(Color::rgb(0x20, 0x40, 0x60).into());
    slide.hidden = true;
    slide.shapes.push(geometry(
        "Rounded 1",
        Frame {
            rotation: 30.0,
            flip_h: true,
            ..Frame::new(914_400, 914_400, 1_828_800, 914_400)
        },
        Geometry {
            preset: "roundRect".into(),
            adjustments: vec![kernova_slides::Adjustment {
                name: "adj".into(),
                value: 25_000,
            }],
            fill: Color::rgb(0x11, 0x22, 0x33).into(),
            outline: Some(Outline {
                dash: Dash::Dash,
                ..Outline::new(Color::rgb(0xFF, 0, 0), 25_400)
            }),
            text: TextBody {
                anchor: Some(VerticalAnchor::Middle),
                ..colored("圆角", Color::rgb(0xFF, 0xFF, 0xCC))
            },
            ..Geometry::default()
        },
    ));
    slide.shapes.push(geometry(
        "Arrow 2",
        Frame {
            flip_v: true,
            ..Frame::new(0, 3_000_000, 2_000_000, 1_000_000)
        },
        Geometry {
            preset: "straightConnector1".into(),
            outline: Some(Outline {
                head: LineEndKind::Oval.into(),
                tail: LineEndKind::Triangle.into(),
                ..Outline::new(Color::BLACK, 12_700)
            }),
            ..Geometry::default()
        },
    ));
    slide.shapes.push(geometry(
        "TextBox 3",
        Frame::new(6_000_000, 5_000_000, 3_000_000, 400_000),
        Geometry {
            text: TextBody {
                wrap: false,
                ..TextBody::from_text("Text box\twith a tab")
            },
            text_box: true,
            ..Geometry::default()
        },
    ));
    slide.shapes.push(Shape::new(
        ShapeId(0),
        "Picture 4",
        Frame {
            rotation: 90.0,
            ..Frame::new(5_000_000, 3_000_000, 762_000, 381_000)
        },
        ShapeKind::Picture(Picture {
            image,
            crop: Crop {
                left: 0.1,
                top: 0.0,
                right: 0.25,
                bottom: -0.05,
            },
        }),
    ));
    let mut table = Table::new(3, 3, 3_657_600, 1_111_250);
    table.rows[0].cells[0].text = TextBody::from_text("A1");
    table.rows[0].cells[0].column_span = 2;
    table.rows[0].cells[2].text = colored("C1", Color::rgb(0x33, 0x33, 0x00));
    table.rows[0].cells[2].fill = Some(Color::rgb(0xFF, 0xEE, 0x00).into());
    table.rows[1].cells[0].row_span = 2;
    table.rows[1].cells[0].column_span = 2;
    table.rows[1].cells[0].text = TextBody {
        anchor: Some(VerticalAnchor::Middle),
        ..TextBody::from_text("合并")
    };
    table.rows[2].cells[2].text = TextBody::from_text("C3");
    slide.shapes.push(Shape::new(
        ShapeId(0),
        "Table 5",
        Frame::new(4_572_000, 457_200, 3_657_600, 1_111_250),
        ShapeKind::Table(table),
    ));
    builder.push(slide);

    // 4. Two content placeholders and a picture placeholder.
    let mut slide = Slide::new(SlideId(0), Layout::TwoContent);
    slide.shapes.push(placeholder(
        PlaceholderKind::Title,
        0,
        Frame::new(838_200, 365_125, 10_515_600, 1_325_563),
        TextBody::default(),
    ));
    slide.shapes.push(placeholder(
        PlaceholderKind::Object,
        1,
        Frame::new(838_200, 1_825_625, 5_181_600, 4_351_338),
        TextBody::from_text("左"),
    ));
    slide.shapes.push(placeholder(
        PlaceholderKind::Body,
        2,
        Frame::new(6_172_200, 1_825_625, 5_181_600, 4_351_338),
        TextBody::from_text("右"),
    ));
    let mut picture = Shape::new(
        ShapeId(0),
        "Picture Placeholder 4",
        Frame::new(100, 200, 300, 400),
        ShapeKind::Picture(Picture {
            image,
            crop: Crop::default(),
        }),
    );
    picture.placeholder = Some(Placeholder {
        kind: PlaceholderKind::Picture,
        index: 13,
    });
    slide.shapes.push(picture);
    builder.push(slide);

    // 5. An empty slide of each remaining layout.
    for layout in [Layout::SectionHeader, Layout::TitleOnly] {
        builder.push(Slide::new(SlideId(0), layout));
    }
    builder.build()
}

/// The parts of a minimal presentation around the given slide trees:
/// each slide's `p:cSld` content is given whole. The slides use one
/// layout, whose `p:spTree` children are `layout`; the layout's master has
/// `master` and, if given, the theme `theme`.
pub fn deck(slides: &[&str], layout: &str, master: &str, theme: Option<&str>) -> Vec<u8> {
    let ns = format!(r#"xmlns:a="{A}" xmlns:r="{R}" xmlns:p="{P}""#);
    let tree = |content: &str| {
        format!(
            r#"<p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{content}</p:spTree>"#
        )
    };
    let rels = |list: &[(&str, &str, &str)]| {
        let mut out = String::from(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (id, kind, target) in list {
            out.push_str(&format!(
                r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
            ));
        }
        out.push_str("</Relationships>");
        out
    };
    let mut parts: Vec<(String, String)> = Vec::new();
    let ids: String = (0..slides.len())
        .map(|n| format!(r#"<p:sldId id="{}" r:id="rIdS{n}"/>"#, 256 + n))
        .collect();
    parts.push((
        "ppt/presentation.xml".into(),
        format!(
            r#"<p:presentation {ns}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rIdM"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#
        ),
    ));
    let mut list = vec![("rIdM", "slideMaster", "slideMasters/slideMaster1.xml")];
    let targets: Vec<(String, String)> = (0..slides.len())
        .map(|n| (format!("rIdS{n}"), format!("slides/slide{}.xml", n + 1)))
        .collect();
    for (id, target) in &targets {
        list.push((id, "slide", target));
    }
    parts.push(("ppt/_rels/presentation.xml.rels".into(), rels(&list)));
    parts.push((
        "_rels/.rels".into(),
        rels(&[("rId1", "officeDocument", "ppt/presentation.xml")]),
    ));
    for (n, slide) in slides.iter().enumerate() {
        parts.push((
            format!("ppt/slides/slide{}.xml", n + 1),
            format!(r#"<p:sld {ns}><p:cSld>{}</p:cSld></p:sld>"#, tree(slide)),
        ));
        parts.push((
            format!("ppt/slides/_rels/slide{}.xml.rels", n + 1),
            rels(&[
                ("rIdL", "slideLayout", "../slideLayouts/slideLayout1.xml"),
                ("rIdImg", "image", "../media/image1.png"),
                ("rIdMissing", "image", "../media/missing.png"),
                ("rIdOut", "image", "../../../../outside.png"),
            ]),
        ));
    }
    parts.push((
        "ppt/slideLayouts/slideLayout1.xml".into(),
        format!(
            r#"<p:sldLayout {ns} type="obj"><p:cSld>{}</p:cSld></p:sldLayout>"#,
            tree(layout)
        ),
    ));
    parts.push((
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(),
        rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]),
    ));
    parts.push((
        "ppt/slideMasters/slideMaster1.xml".into(),
        format!(
            r#"<p:sldMaster {ns}><p:cSld>{}</p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/></p:sldMaster>"#,
            tree(master)
        ),
    ));
    parts.push((
        "ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),
        rels(&[("rId1", "theme", "../theme/theme1.xml")]),
    ));
    if let Some(theme) = theme {
        parts.push(("ppt/theme/theme1.xml".into(), theme.to_owned()));
    }
    let mut bytes: Vec<(&str, Vec<u8>)> = parts
        .iter()
        .map(|(name, xml)| (name.as_str(), xml.as_bytes().to_vec()))
        .collect();
    bytes.push(("ppt/media/image1.png", png()));
    let refs: Vec<(&str, &[u8])> = bytes.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    package(&refs)
}

/// A `p:sp` with the given non-visual properties' `p:nvPr` content, shape
/// properties and text.
pub fn sp(id: u32, nv_pr: &str, sp_pr: &str, text: &str) -> String {
    let body = if text.is_empty() {
        String::new()
    } else {
        format!(r#"<p:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody>"#)
    };
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Shape {id}"/><p:cNvSpPr/><p:nvPr>{nv_pr}</p:nvPr></p:nvSpPr><p:spPr>{sp_pr}</p:spPr>{body}</p:sp>"#
    )
}

pub fn xfrm(x: i64, y: i64, cx: i64, cy: i64) -> String {
    format!(r#"<a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm>"#)
}
