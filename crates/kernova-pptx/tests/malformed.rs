//! Broken and hostile input yields errors or warnings, never panics.

mod common;

use common::{deck, package, sp, xfrm};
use kernova_pptx::PptxError;

const ROOT_RELS: &str = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/></Relationships>"#;

const PRESENTATION: &str = r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst></p:presentation>"#;

fn import_parts(parts: &[(&str, &str)]) -> Result<kernova_pptx::ImportedPresentation, PptxError> {
    let parts: Vec<(&str, &[u8])> = parts.iter().map(|(n, c)| (*n, c.as_bytes())).collect();
    kernova_pptx::import(&package(&parts))
}

#[test]
fn not_a_zip() {
    assert!(matches!(
        kernova_pptx::import(b"hello"),
        Err(PptxError::Zip(_))
    ));
    assert!(matches!(kernova_pptx::import(b""), Err(PptxError::Zip(_))));
    assert!(kernova_pptx::import(b"PK\x03\x04garbage").is_err());
}

#[test]
fn legacy_ppt_is_explained() {
    let mut ole = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    ole.resize(512, 0);
    let error = kernova_pptx::import(&ole).unwrap_err();
    let message = error.to_string();
    assert!(
        message.contains(".ppt") && message.contains("密码"),
        "{message}"
    );
}

#[test]
fn missing_or_wrong_main_part() {
    assert!(matches!(
        import_parts(&[("hello.txt", "hi")]),
        Err(PptxError::Invalid(_))
    ));
    // The relationship points nowhere and there is no fallback either.
    assert!(matches!(
        import_parts(&[("_rels/.rels", ROOT_RELS)]),
        Err(PptxError::Invalid(_))
    ));
    // A Word document is not a presentation.
    let word =
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;
    let error =
        import_parts(&[("_rels/.rels", ROOT_RELS), ("ppt/presentation.xml", word)]).unwrap_err();
    assert!(error.to_string().contains("Word"), "{error}");
}

#[test]
fn missing_package_relationships_fall_back_to_the_usual_path() {
    let imported = import_parts(&[("ppt/presentation.xml", PRESENTATION)]).unwrap();
    // Its one slide cannot be found, which is said once.
    assert!(imported.presentation.slides().is_empty());
    assert_eq!(imported.warnings, ["有的幻灯片无法读取，先不显示。"]);
}

#[test]
fn broken_presentation_xml() {
    for broken in [
        "<p:presentation><p:sldIdLst></p:presentation>",
        "<p:presentation",
        "",
        "not xml at all",
    ] {
        match import_parts(&[("_rels/.rels", ROOT_RELS), ("ppt/presentation.xml", broken)]) {
            Err(PptxError::Xml { part, .. }) => assert_eq!(part, "ppt/presentation.xml"),
            other => panic!("{broken:?} gave {other:?}"),
        }
    }
}

#[test]
fn broken_slides_are_skipped() {
    let good = sp(2, "", &xfrm(0, 0, 10, 10), "good");
    let bytes = deck(&[&good, "<p:sp><p:nvSpPr>", &good], "", "", None);
    // The second slide's XML is cut short.
    let imported = kernova_pptx::import(&bytes).unwrap();
    assert_eq!(imported.presentation.slides().len(), 2);
    assert_eq!(imported.warnings, ["有的幻灯片无法读取，先不显示。"]);
}

#[test]
fn bad_relationships_and_parts() {
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
        <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="../../../../etc/passwd"/>
        <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="https://example.com/x.xml" TargetMode="External"/>
        <Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme" Target="slides/slide1.xml"/>
        <Relationship Id="rId5" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide" Target="slides/slide1.xml"/>
        <Relationship Target="slides/no-id.xml"/>
    </Relationships>"#;
    let presentation = r#"<p:presentation xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId3"/><p:sldId id="258" r:id="rId4"/><p:sldId id="259"/><p:sldId id="260" r:id="rId5"/><p:sldId id="261" r:id="rId5"/></p:sldIdLst><p:sldSz cx="-5" cy="99999999999999999999"/></p:presentation>"#;
    // A slide whose layout relationship points at itself, with a picture
    // whose relationship is external.
    let slide = format!(
        r#"<p:sld xmlns:a="{a}" xmlns:p="{p}" xmlns:r="{r}"><p:cSld><p:spTree>{shape}<p:pic><p:nvPicPr><p:cNvPr id="3" name="x"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rIdX"/></p:blipFill><p:spPr/></p:pic></p:spTree></p:cSld></p:sld>"#,
        a = common::A,
        p = common::P,
        r = common::R,
        shape = sp(2, r#"<p:ph type="title"/>"#, "", "kept"),
    );
    let slide_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rIdL" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout" Target="slide1.xml"/><Relationship Id="rIdX" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="http://example.com/a.png" TargetMode="External"/></Relationships>"#;
    let imported = import_parts(&[
        ("_rels/.rels", ROOT_RELS),
        ("ppt/presentation.xml", presentation),
        ("ppt/_rels/presentation.xml.rels", rels),
        ("ppt/slides/slide1.xml", &slide),
        ("ppt/slides/_rels/slide1.xml.rels", slide_rels),
    ])
    .unwrap();
    let pres = imported.presentation;
    // The one real slide is read once, though listed twice.
    assert_eq!(pres.slides().len(), 1);
    assert_eq!(pres.slides()[0].plain_text(), "kept");
    // The picture outside the file has a card.
    assert_eq!(pres.slides()[0].shapes.len(), 2);
    // The absurd size is clamped.
    assert!(pres.slide_size().is_valid());
    assert!(
        imported
            .warnings
            .contains(&"有的幻灯片无法读取，先不显示。".to_owned())
    );
}

#[test]
fn absurd_values_are_clamped() {
    let shapes = [
        r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="a"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm rot="99999999999" flipH="maybe"><a:off x="1e999" y="-99999999999999999999"/><a:ext cx="NaN" cy="-7"/></a:xfrm><a:prstGeom prst="noSuchShape"><a:avLst><a:gd name="adj" fmla="*/ 1 2 3"/></a:avLst></a:prstGeom><a:ln w="999999999999"><a:solidFill><a:srgbClr val="123456"/></a:solidFill></a:ln></p:spPr><p:txBody><a:bodyPr anchor="sideways"/><a:p><a:pPr lvl="200" algn="??"><a:lnSpc><a:spcPct val="-5"/></a:lnSpc><a:buAutoNum type="bogus" startAt="-4"/></a:pPr><a:r><a:rPr sz="999999999" baseline="x"><a:hlinkClick r:id="rIdNone"/></a:rPr><a:t>x</a:t></a:r><a:fld type="&lt;bad&gt;"><a:t>f</a:t></a:fld></a:p></p:txBody></p:sp>"#.to_owned(),
        // A table whose rows have too few and too many cells, and spans
        // that run off it.
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="3" name="t"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm rot="5400000"><a:off x="0" y="0"/><a:ext cx="100" cy="100"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr><a:tableStyleId>not-a-guid</a:tableStyleId></a:tblPr><a:tblGrid><a:gridCol w="50"/><a:gridCol w="-50"/></a:tblGrid><a:tr h="10"><a:tc gridSpan="9" rowSpan="9"><a:txBody><a:bodyPr/><a:p><a:r><a:t>a</a:t></a:r></a:p></a:txBody></a:tc></a:tr><a:tr h="10"><a:tc/><a:tc/><a:tc/></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#.to_owned(),
        // Kinds of content that get a card.
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="4" name="c"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"/></a:graphic></p:graphicFrame><p:contentPart r:id="x"/>"#.to_owned(),
    ];
    let slide = shapes.concat();
    let imported = kernova_pptx::import(&deck(&[&slide], "", "", None)).unwrap();
    let pres = imported.presentation;
    let shapes = &pres.slides()[0].shapes;
    assert_eq!(shapes.len(), 4);
    let frame = shapes[0].frame;
    assert_eq!(frame.y, -kernova_slides::MAX_COORDINATE);
    assert_eq!((frame.width, frame.height), (0, 0));
    let kernova_slides::ShapeKind::Geometry(geometry) = &shapes[0].kind else {
        panic!()
    };
    assert_eq!(geometry.preset, "rect");
    assert_eq!(
        geometry.outline.as_ref().unwrap().width,
        kernova_slides::MAX_LINE_WIDTH
    );
    let paragraph = &geometry.text.paragraphs[0];
    assert_eq!(paragraph.level, kernova_slides::MAX_LEVEL);
    assert_eq!(
        paragraph.bullet,
        Some(kernova_slides::Bullet::Numbered {
            scheme: "arabicPeriod".into(),
            start: 1
        })
    );
    assert_eq!(
        paragraph.runs[0].format.size,
        Some(kernova_slides::MAX_FONT_SIZE)
    );
    assert_eq!(paragraph.runs[0].format.link, None);
    assert_eq!(paragraph.runs[1].field, None);
    let kernova_slides::ShapeKind::Table(table) = &shapes[1].kind else {
        panic!()
    };
    assert_eq!(shapes[1].frame.rotation, 0.0);
    assert_eq!(table.columns, [50, 0]);
    assert!(table.rows.iter().all(|row| row.cells.len() == 2));
    assert!(
        table.rows[0]
            .cells
            .iter()
            .all(|c| c.row_span == 1 && c.column_span == 1)
    );
    assert_eq!(table.style, None);
    for warning in [
        "自定义形状（如任意多边形）先显示成矩形。",
        "有的表格格式有误，缺少的单元格显示成空的。",
    ] {
        assert!(
            imported.warnings.contains(&warning.to_owned()),
            "{warning}: {:?}",
            imported.warnings
        );
    }
    assert_eq!(imported.kept, ["图表 1 个", "墨迹 1 处"]);
    // Whatever came in can be written and read back unchanged.
    let again = kernova_pptx::import(&kernova_pptx::export(&pres).unwrap()).unwrap();
    assert_eq!(again.presentation, pres);
}

#[test]
fn many_shapes_are_capped() {
    let shape = sp(2, "", &xfrm(0, 0, 1, 1), "");
    let slide = shape.repeat(10_050);
    let imported = kernova_pptx::import(&deck(&[&slide], "", "", None)).unwrap();
    assert_eq!(imported.presentation.slides()[0].shapes.len(), 10_000);
    assert!(
        imported
            .warnings
            .contains(&"有的幻灯片上形状太多，只显示前 10000 个。".to_owned())
    );
}

#[test]
fn unknown_pictures_are_reported() {
    // An EMF picture, which Kernova does not read.
    let emf_slide = r#"<p:pic><p:nvPicPr><p:cNvPr id="2" name="x"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rIdEmf"/></p:blipFill><p:spPr/></p:pic>"#;
    let bytes = deck(&[emf_slide], "", "", None);
    let mut parts = common::unzip(&bytes);
    for (name, content) in &mut parts {
        if name.ends_with("slide1.xml.rels") {
            let xml = String::from_utf8(content.clone()).unwrap();
            *content = xml
                .replace("</Relationships>", r#"<Relationship Id="rIdEmf" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image2.emf"/></Relationships>"#)
                .into_bytes();
        }
    }
    parts.push((
        "ppt/media/image2.emf".into(),
        b"\x01\x00\x00\x00 EMF".to_vec(),
    ));
    let refs: Vec<(&str, &[u8])> = parts
        .iter()
        .map(|(n, c)| (n.as_str(), c.as_slice()))
        .collect();
    let imported = kernova_pptx::import(&package(&refs)).unwrap();
    let shapes = &imported.presentation.slides()[0].shapes;
    assert!(shapes.len() == 1 && shapes[0].image().is_some());
    assert_eq!(imported.kept, ["无法显示的图片（如 EMF、WMF） 1 张"]);
}
