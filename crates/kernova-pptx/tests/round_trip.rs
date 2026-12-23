//! Export followed by import gives the presentation back.

mod common;

use common::{full_presentation, part, unzip};
use kernova_slides::{Layout, Origin, Presentation, ShapeKind, SlideId};

/// Writes the file where `KERNOVA_PPTX_OUT` points, for checking it in
/// other programs by hand.
fn keep(name: &str, bytes: &[u8]) {
    if let Ok(dir) = std::env::var("KERNOVA_PPTX_OUT") {
        std::fs::write(format!("{dir}/{name}"), bytes).unwrap();
    }
}

#[test]
fn full_presentation_round_trips() {
    let pres = full_presentation();
    let bytes = kernova_pptx::export(&pres).unwrap();
    keep("full.pptx", &bytes);
    // Every part is well-formed XML, apart from the picture.
    for (name, content) in unzip(&bytes) {
        if name.ends_with(".png") {
            continue;
        }
        let text = String::from_utf8(content).unwrap();
        assert!(
            kernova_ooxml::xml::parse(text.as_bytes()).is_ok(),
            "{name} is not well-formed"
        );
    }
    let imported = kernova_pptx::import(&bytes).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let back = imported.presentation;
    assert_eq!(back.meta(), pres.meta());
    assert_eq!(back.slide_size(), pres.slide_size());
    for (a, b) in back.slides().iter().zip(pres.slides()) {
        for (x, y) in a.shapes.iter().zip(&b.shapes) {
            assert_eq!(x, y, "shape {} on slide {}", y.name, b.id);
        }
        assert_eq!(a, b);
    }
    assert_eq!(back, pres);
}

#[test]
fn package_lists_what_it_holds() {
    let bytes = kernova_pptx::export(&full_presentation()).unwrap();
    let types = part(&bytes, "[Content_Types].xml").unwrap();
    for name in unzip(&bytes)
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| name.ends_with(".xml") && name != "[Content_Types].xml")
    {
        assert!(types.contains(&format!("PartName=\"/{name}\"")), "{name}");
    }
    assert!(types.contains("Extension=\"png\""));
    let presentation = part(&bytes, "ppt/presentation.xml").unwrap();
    assert!(presentation.contains("<p:sldId id=\"256\" r:id=\"rId2\"/>"));
    assert!(presentation.contains("<p:sldSz cx=\"12192000\" cy=\"6858000\"/>"));
    assert!(presentation.contains("p:notesMasterIdLst"));
    // Only the slide with notes gets a notes slide.
    let names: Vec<String> = unzip(&bytes).into_iter().map(|(name, _)| name).collect();
    assert!(names.contains(&"ppt/notesSlides/notesSlide1.xml".to_owned()));
    assert!(!names.contains(&"ppt/notesSlides/notesSlide2.xml".to_owned()));
    // The picture is stored once, though two slides show it.
    assert_eq!(
        names.iter().filter(|n| n.starts_with("ppt/media/")).count(),
        1
    );
    // The hyperlink is an external relationship of its slide.
    let rels = part(&bytes, "ppt/slides/_rels/slide2.xml.rels").unwrap();
    assert!(
        rels.contains("Target=\"https://example.com/路径?q=1&amp;r=2\" TargetMode=\"External\"")
    );
    let app = part(&bytes, "docProps/app.xml").unwrap();
    assert!(app.contains("<Slides>6</Slides>") && app.contains("<HiddenSlides>1</HiddenSlides>"));
}

/// Characters a URI may not hold are escaped, as PowerPoint wants; the
/// link comes back escaped.
#[test]
fn links_are_escaped() {
    let mut pres = Presentation::new();
    let slide = pres
        .edit(Origin::User, |tx| tx.add_slide(0, Layout::Blank))
        .unwrap()
        .0;
    pres.edit(Origin::User, |tx| {
        let shape = tx.add_text_box(slide, kernova_slides::Frame::new(0, 0, 10, 10), "x")?;
        tx.format_text(shape, |format| {
            format.link = Some(" https://example.com/a b\"c ".into())
        })
    })
    .unwrap();
    let bytes = kernova_pptx::export(&pres).unwrap();
    let rels = part(&bytes, "ppt/slides/_rels/slide1.xml.rels").unwrap();
    assert!(
        rels.contains("Target=\"https://example.com/a%20b%22c\""),
        "{rels}"
    );
    let back = kernova_pptx::import(&bytes).unwrap().presentation;
    let run = &back.slides()[0].shapes[0].text().unwrap().paragraphs[0].runs[0];
    assert_eq!(
        run.format.link.as_deref(),
        Some("https://example.com/a%20b%22c")
    );
}

#[test]
fn empty_presentations_round_trip() {
    let pres = Presentation::new();
    let bytes = kernova_pptx::export(&pres).unwrap();
    keep("empty.pptx", &bytes);
    let presentation = part(&bytes, "ppt/presentation.xml").unwrap();
    assert!(!presentation.contains("sldIdLst"));
    let imported = kernova_pptx::import(&bytes).unwrap();
    assert_eq!(imported.presentation, pres);
    assert!(imported.warnings.is_empty());
}

#[test]
fn edited_presentations_round_trip() {
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| {
        for (index, layout) in Layout::ALL.into_iter().enumerate() {
            tx.add_slide(index, layout)?;
        }
        let first = tx.presentation().slides()[0].shapes[0].id;
        tx.set_text(first, "由编辑生成")?;
        tx.add_text_box(
            SlideId(6),
            kernova_slides::Frame::new(0, 0, 4_000_000, 1_000_000),
            "文本框",
        )?;
        tx.add_geometry(
            SlideId(6),
            "ellipse",
            kernova_slides::Frame::new(0, 0, 1_000_000, 1_000_000),
        )?;
        let table = tx.add_table(
            SlideId(6),
            2,
            2,
            kernova_slides::Frame::new(0, 2_000_000, 4_000_000, 740_000),
        )?;
        tx.set_cell_text(table, 0, 1, "表头")?;
        tx.set_notes(SlideId(2), "备注")
    })
    .unwrap();
    let bytes = kernova_pptx::export(&pres).unwrap();
    keep("edited.pptx", &bytes);
    let back = kernova_pptx::import(&bytes).unwrap();
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    assert_eq!(back.presentation, pres);
}

#[test]
fn gradient_and_picture_backgrounds_are_written() {
    use kernova_slides::{Color, Gradient, ImageData, PictureFill, PictureMode, picture_fill};
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| {
        let first = tx.add_slide(0, Layout::Blank)?;
        let second = tx.add_slide(1, Layout::Blank)?;
        tx.set_background(
            first,
            Some(
                Gradient::linear(
                    Color::rgb(0x10, 0x20, 0x30),
                    Color::rgb(0xF0, 0xE0, 0xD0),
                    90.0,
                )
                .into(),
            ),
        )?;
        let image = tx.add_image(ImageData::from_bytes(common::png()).unwrap())?;
        let tiled = PictureFill {
            mode: PictureMode::tiled(),
            ..picture_fill(image)
        };
        tx.set_background(second, Some(tiled.into()))
    })
    .unwrap();
    let bytes = kernova_pptx::export(&pres).unwrap();
    keep("backgrounds.pptx", &bytes);
    let first = part(&bytes, "ppt/slides/slide1.xml").unwrap();
    for wanted in [
        "<p:bg><p:bgPr><a:gradFill",
        "<a:gs pos=\"0\"><a:srgbClr val=\"102030\"/></a:gs>",
        "<a:gs pos=\"100000\"><a:srgbClr val=\"F0E0D0\"/></a:gs>",
        "<a:lin ang=\"5400000\"",
    ] {
        assert!(first.contains(wanted), "{wanted} not in {first}");
    }
    let second = part(&bytes, "ppt/slides/slide2.xml").unwrap();
    assert!(second.contains("<a:blipFill"), "{second}");
    assert!(second.contains("<a:tile "), "{second}");
    let rels = part(&bytes, "ppt/slides/_rels/slide2.xml.rels").unwrap();
    let target = rels
        .split("Target=\"../media/")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .expect("the picture is related");
    assert!(
        unzip(&bytes)
            .iter()
            .any(|(name, _)| name == &format!("ppt/media/{target}")),
        "ppt/media/{target} is missing"
    );
    // The file opens again, whatever of the backgrounds is read back.
    kernova_pptx::import(&bytes).unwrap();
}

#[test]
fn transitions_round_trip() {
    use kernova_slides::{Advance, Effect, Transition};
    let effects: Vec<Effect> = Effect::ALL.into_iter().flat_map(Effect::options).collect();
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| {
        for (index, effect) in effects.iter().enumerate() {
            let slide = tx.add_slide(index, Layout::Title)?;
            tx.set_transition(slide, Some(Transition::new(*effect)))?;
        }
        let last = tx.add_slide(effects.len(), Layout::Title)?;
        let advance = Advance {
            on_click: false,
            after: Some(61.5),
        };
        tx.set_advance(last, advance)
    })
    .unwrap();
    let bytes = kernova_pptx::export(&pres).unwrap();
    keep("transitions.pptx", &bytes);
    let back = kernova_pptx::import(&bytes).unwrap();
    assert!(back.warnings.is_empty(), "{:?}", back.warnings);
    assert!(back.kept.is_empty(), "{:?}", back.kept);
    assert_eq!(back.presentation, pres);
    let last = format!("ppt/slides/slide{}.xml", effects.len() + 1);
    let last = part(&bytes, &last).unwrap();
    let written = "</p:clrMapOvr><p:transition advClick=\"0\" advTm=\"61500\"/></p:sld>";
    assert!(last.contains(written), "{last}");
}

/// Text without a colour of its own is written on a filled shape in what can
/// be read there. Office would write it in the slide's text colour, so the
/// file says it; and what an Office file leaves to that colour stays it.
#[test]
fn text_on_filled_shapes_is_the_same_in_office() {
    use kernova_slides::{Color, Frame};
    let night = Color::rgb(0x20, 0x38, 0x64);
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| {
        let slide = tx.add_slide(0, Layout::Blank)?;
        let shape = tx.add_geometry(slide, "rect", Frame::new(0, 0, 900_000, 600_000))?;
        tx.set_fill(shape, night)?;
        tx.set_text(shape, "夜")?;
        let table = tx.add_table(slide, 2, 1, Frame::new(0, 0, 900_000, 600_000))?;
        tx.set_cell_text(table, 1, 0, "格")?;
        tx.update_shape(table, |shape| {
            if let ShapeKind::Table(table) = &mut shape.kind {
                table.rows[1].cells[0].fill = Some(night.into());
            }
        })
    })
    .unwrap();
    let bytes = kernova_pptx::export(&pres).unwrap();
    keep("text-on-fills.pptx", &bytes);
    let back = kernova_pptx::import(&bytes).unwrap().presentation;
    for shape in &back.slides()[0].shapes {
        let written = shape
            .text_bodies()
            .into_iter()
            .find(|text| !text.is_empty());
        let color = written.unwrap().paragraphs[0].runs[0].format.color;
        assert_eq!(color.unwrap().to_hex(), "FFFFFF", "{}", shape.name);
    }

    // Without what Kernova says of it, it is black in Office, and here.
    let slide = part(&bytes, "ppt/slides/slide1.xml").unwrap();
    let white = "<a:solidFill><a:schemeClr val=\"lt1\"/></a:solidFill>";
    assert_eq!(slide.matches(white).count(), 2, "{slide}");
    let slide = slide.replace(white, "");
    let parts = unzip(&bytes);
    let parts: Vec<(&str, &[u8])> = parts
        .iter()
        .map(|(name, content)| match name.as_str() {
            "ppt/slides/slide1.xml" => (name.as_str(), slide.as_bytes()),
            _ => (name.as_str(), &content[..]),
        })
        .collect();
    let plain = kernova_pptx::import(&common::package(&parts)).unwrap();
    for shape in &plain.presentation.slides()[0].shapes {
        let written = shape
            .text_bodies()
            .into_iter()
            .find(|text| !text.is_empty());
        let color = written.unwrap().paragraphs[0].runs[0].format.color;
        assert_eq!(color.unwrap().to_hex(), "000000", "{}", shape.name);
    }
}

#[test]
fn freeforms_are_written_with_their_formulas() {
    use kernova_drawing::custom::{CustomGeometry, CustomPath, Guide, Step, Value};
    use kernova_drawing::geometry::Shade;
    use kernova_slides::{Color, Frame, Freeform, Geometry, Outline};

    let guide = |name: &str, formula: &str| Guide {
        name: name.into(),
        formula: formula.into(),
    };
    fn at<const N: usize>(values: [&str; N]) -> [Value; N] {
        values.map(Value::parse)
    }
    // A tab with round upper corners, and a wave across it in its own
    // coordinates.
    let custom = CustomGeometry {
        adjustments: vec![guide("adj", "val 30000")],
        guides: vec![
            guide("c", "*/ ss adj 100000"),
            guide("x2", "+- r 0 c"),
            guide("low", "*/ h 3 4"),
        ],
        text: Some(at(["c", "t", "x2", "low"])),
        paths: vec![
            CustomPath {
                steps: vec![
                    Step::MoveTo(at(["l", "c"])),
                    Step::ArcTo(at(["c", "c", "cd2", "cd4"])),
                    Step::LineTo(at(["x2", "t"])),
                    Step::ArcTo(at(["c", "c", "3cd4", "cd4"])),
                    Step::LineTo(at(["r", "b"])),
                    Step::LineTo(at(["l", "b"])),
                    Step::Close,
                ],
                ..CustomPath::default()
            },
            CustomPath {
                width: 100,
                height: 100,
                fill: Shade::None,
                steps: vec![
                    Step::MoveTo(at(["0", "75"])),
                    Step::CubicTo(at(["33", "50", "66", "100", "100", "75"])),
                ],
                ..CustomPath::default()
            },
        ],
        ..CustomGeometry::default()
    };
    let mut geometry = Geometry {
        fill: Color::rgb(0x44, 0x72, 0xC4).into(),
        outline: Some(Outline::new(Color::rgb(0x1F, 0x38, 0x64), 25_400)),
        ..Geometry::default()
    };
    geometry.set_custom(Freeform::new(custom).unwrap());
    let mut pres = Presentation::new();
    pres.edit(Origin::User, |tx| {
        let slide = tx.add_slide(0, Layout::Blank)?;
        let frame = Frame::new(1_270_000, 1_270_000, 5_080_000, 2_540_000);
        tx.add_shape(slide, common::geometry("自由形状", frame, geometry))
    })
    .unwrap();
    let bytes = kernova_pptx::export(&pres).unwrap();
    keep("freeform.pptx", &bytes);
    let slide = part(&bytes, "ppt/slides/slide1.xml").unwrap();
    for wanted in [
        "</a:xfrm><a:custGeom><a:avLst><a:gd name=\"adj\" fmla=\"val 30000\"/></a:avLst>",
        "<a:ahLst/><a:cxnLst/><a:rect l=\"c\" t=\"t\" r=\"x2\" b=\"low\"/><a:pathLst><a:path>",
        "<a:arcTo wR=\"c\" hR=\"c\" stAng=\"3cd4\" swAng=\"cd4\"/>",
        "<a:path w=\"100\" h=\"100\" fill=\"none\"><a:moveTo>",
        "</a:pathLst></a:custGeom><a:solidFill>",
    ] {
        assert!(slide.contains(wanted), "{wanted} not in {slide}");
    }
    assert!(!slide.contains("a:prstGeom"), "{slide}");
}
