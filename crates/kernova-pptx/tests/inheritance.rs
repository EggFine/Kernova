//! What slides take from their layout, master and theme, and shapes from
//! the groups around them.

mod common;

use common::{deck, sp, xfrm};
use kernova_slides::{Color, Frame, Layout, PlaceholderKind, Presentation, ShapeKind, ThemeSlot};

fn import(
    slides: &[&str],
    layout: &str,
    master: &str,
    theme: Option<&str>,
) -> (Presentation, Vec<String>) {
    let bytes = deck(slides, layout, master, theme);
    let imported = kernova_pptx::import(&bytes).unwrap();
    (imported.presentation, imported.warnings)
}

fn frames(pres: &Presentation) -> Vec<Frame> {
    pres.slides()[0].shapes.iter().map(|s| s.frame).collect()
}

const MASTER: &str = concat!(
    r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="t"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="10" y="20"/><a:ext cx="30" cy="40"/></a:xfrm></p:spPr></p:sp>"#,
    r#"<p:sp><p:nvSpPr><p:cNvPr id="3" name="b"/><p:cNvSpPr/><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="100" y="200"/><a:ext cx="300" cy="400"/></a:xfrm></p:spPr></p:sp>"#,
    r#"<p:sp><p:nvSpPr><p:cNvPr id="4" name="n"/><p:cNvSpPr/><p:nvPr><p:ph type="sldNum" idx="4"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="7" y="8"/><a:ext cx="9" cy="10"/></a:xfrm></p:spPr></p:sp>"#,
);

#[test]
fn placeholders_take_their_frames_from_layout_then_master() {
    // The layout moves the title and a second content placeholder, and
    // leaves the first to the master.
    let layout = [
        sp(2, r#"<p:ph type="title"/>"#, &xfrm(1, 2, 3, 4), ""),
        sp(3, r#"<p:ph idx="1"/>"#, "", ""),
        sp(4, r#"<p:ph idx="2"/>"#, &xfrm(5000, 6000, 7000, 8000), ""),
        sp(5, r#"<p:ph type="sldNum" sz="quarter" idx="12"/>"#, "", ""),
    ]
    .concat();
    let slide = [
        // A centred title matches the layout's title.
        sp(2, r#"<p:ph type="ctrTitle"/>"#, "", "标题"),
        // Matched by index: the layout's has no frame, so the master's
        // body gives it.
        sp(3, r#"<p:ph idx="1"/>"#, "", "one"),
        sp(4, r#"<p:ph idx="2"/>"#, "", "two"),
        // A frame of its own wins.
        sp(5, r#"<p:ph idx="2"/>"#, &xfrm(9, 9, 9, 9), "own"),
        // Matched by kind, though the indices differ.
        sp(6, r#"<p:ph type="sldNum" idx="99"/>"#, "", "3"),
        // No match on the layout: the master's body, as for any content.
        sp(7, r#"<p:ph type="chart" idx="77"/>"#, "", ""),
    ]
    .concat();
    let (pres, warnings) = import(&[&slide], &layout, MASTER, None);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        frames(&pres),
        [
            Frame::new(1, 2, 3, 4),
            Frame::new(100, 200, 300, 400),
            Frame::new(5000, 6000, 7000, 8000),
            Frame::new(9, 9, 9, 9),
            Frame::new(7, 8, 9, 10),
            Frame::new(100, 200, 300, 400),
        ]
    );
    let kinds: Vec<PlaceholderKind> = pres.slides()[0]
        .shapes
        .iter()
        .map(|s| s.placeholder.unwrap().kind)
        .collect();
    use PlaceholderKind::*;
    assert_eq!(
        kinds,
        [CenterTitle, Object, Object, Object, SlideNumber, Chart]
    );
    assert_eq!(pres.slides()[0].title().as_deref(), Some("标题"));
    assert_eq!(pres.slides()[0].layout, Layout::TitleAndContent);
}

#[test]
fn groups_are_flattened_through_every_level() {
    // The outer group shows child space 0..1000 at twice the size, from
    // (10000, 10000). The inner group, at child (100, 100) and 200 square,
    // turns a quarter and mirrors left to right a child space of 0..100.
    let inner = concat!(
        r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="3" name="inner"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>"#,
        r#"<p:grpSpPr><a:xfrm rot="5400000" flipH="1"><a:off x="100" y="100"/><a:ext cx="200" cy="200"/><a:chOff x="0" y="0"/><a:chExt cx="100" cy="100"/></a:xfrm></p:grpSpPr>"#,
    );
    let child = sp(4, "", &xfrm(0, 0, 50, 20), "deep");
    let outer = format!(
        r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="2" name="outer"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="10000" y="10000"/><a:ext cx="2000" cy="2000"/><a:chOff x="0" y="0"/><a:chExt cx="1000" cy="1000"/></a:xfrm></p:grpSpPr>{}{inner}{child}</p:grpSp></p:grpSp>{}"#,
        sp(5, "", &xfrm(500, 500, 100, 100), "plain"),
        sp(6, "", &xfrm(1, 1, 1, 1), "after"),
    );
    let (pres, warnings) = import(&[&outer], "", "", None);
    assert_eq!(warnings, ["组合里的形状在这里各是各的，存回去还是组合。"]);
    let shapes = &pres.slides()[0].shapes;
    let names: Vec<&str> = shapes.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Shape 5", "Shape 4", "Shape 6"]);
    // Scaled and moved by the outer group alone.
    assert_eq!(shapes[0].frame, Frame::new(11000, 11000, 200, 200));
    // In the inner group's child space the child is 50 × 20 at (0, 0):
    // scaled twice to 100 × 40 centred at (150, 120) in the outer group's
    // space; mirrored about the inner group's centre (200, 200) to
    // (250, 120); turned a quarter about it to (280, 250); then the outer
    // group doubles it to 200 × 80 centred at (10560, 10500).
    let deep = shapes[1].frame;
    assert_eq!((deep.width, deep.height), (200, 80));
    assert_eq!((deep.x, deep.y), (10460, 10460));
    assert_eq!(deep.rotation, 90.0);
    assert!(deep.flip_h && !deep.flip_v);
    // The shape after the groups is outside them.
    assert_eq!(shapes[2].frame, Frame::new(1, 1, 1, 1));
}

#[test]
fn deep_and_broken_groups_do_not_break_the_import() {
    // Groups nested as deep as the XML reader allows, with no transforms
    // and some with absurd ones.
    let depth = 60;
    let mut xml = String::new();
    for n in 0..depth {
        let props = if n % 2 == 0 {
            r#"<p:grpSpPr><a:xfrm rot="NaN"><a:off x="1e308" y="-1e308"/><a:ext cx="-5" cy="1e400"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#
        } else {
            "<p:grpSpPr/>"
        };
        xml.push_str(&format!(
            r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="{n}" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>{props}"#
        ));
    }
    xml.push_str(&sp(999, "", &xfrm(10, 10, 10, 10), "bottom"));
    xml.push_str(&"</p:grpSp>".repeat(depth));
    let (pres, _) = import(&[&xml], "", "", None);
    let shape = &pres.slides()[0].shapes[0];
    assert_eq!(shape.plain_text(), "bottom");
    let frame = shape.frame;
    assert!(frame.x.abs() <= kernova_slides::MAX_COORDINATE);
    assert!(frame.width >= 0 && frame.height >= 0);
    // What comes out can be written and read again.
    let again = kernova_pptx::import(&kernova_pptx::export(&pres).unwrap()).unwrap();
    assert_eq!(again.presentation, pres);
}

const THEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="t"><a:themeElements>
<a:clrScheme name="c"><a:dk1><a:srgbClr val="111111"/></a:dk1><a:lt1><a:srgbClr val="FAFAFA"/></a:lt1><a:dk2><a:srgbClr val="222222"/></a:dk2><a:lt2><a:srgbClr val="EEEEEE"/></a:lt2>
<a:accent1><a:srgbClr val="AA0000"/></a:accent1><a:accent2><a:srgbClr val="00AA00"/></a:accent2><a:accent3><a:srgbClr val="0000AA"/></a:accent3><a:accent4><a:srgbClr val="AAAA00"/></a:accent4><a:accent5><a:srgbClr val="00AAAA"/></a:accent5><a:accent6><a:srgbClr val="AA00AA"/></a:accent6><a:hlink><a:srgbClr val="0000FF"/></a:hlink><a:folHlink><a:srgbClr val="800080"/></a:folHlink></a:clrScheme>
<a:fontScheme name="f"><a:majorFont><a:latin typeface="Georgia"/><a:ea typeface=""/><a:font script="Hans" typeface="黑体"/></a:majorFont><a:minorFont><a:latin typeface="Verdana"/><a:ea typeface="宋体"/></a:minorFont></a:fontScheme>
<a:fmtScheme name="m"><a:lnStyleLst><a:ln w="1111"/><a:ln w="2222"/><a:ln w="3333"/></a:lnStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;

#[test]
fn theme_colours_fonts_and_styles_are_resolved() {
    let style = r#"<p:style><a:lnRef idx="2"><a:schemeClr val="accent2"/></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent1"><a:lumMod val="50000"/></a:schemeClr></a:fillRef><a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></p:style>"#;
    let styled = format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="styled"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom></p:spPr>{style}<p:txBody><a:bodyPr/><a:p><a:r><a:rPr><a:latin typeface="+mj-lt"/><a:ea typeface="+mj-ea"/></a:rPr><a:t>白字</a:t></a:r><a:r><a:rPr><a:solidFill><a:schemeClr val="tx2"/></a:solidFill><a:latin typeface="+mn-lt"/><a:ea typeface="+mn-ea"/></a:rPr><a:t>深色</a:t></a:r></a:p></p:txBody></p:sp>"#,
        xfrm(0, 0, 10, 10)
    );
    // A line that gives its own width but leaves its colour to the style.
    let lined = format!(
        r#"<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="3" name="line"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr>{}<a:prstGeom prst="straightConnector1"><a:avLst/></a:prstGeom><a:ln w="5000"><a:prstDash val="sysDot"/><a:tailEnd type="stealth"/></a:ln></p:spPr>{style}</p:cxnSp>"#,
        xfrm(0, 0, 10, 10)
    );
    let background = r#"<p:bg><p:bgPr><a:solidFill><a:schemeClr val="bg2"/></a:solidFill><a:effectLst/></p:bgPr></p:bg>"#;
    let slide = format!("{styled}{lined}");
    let slide = slide.as_str();
    let bytes = deck(&[slide], "", "", Some(THEME));
    // Put the background on the master, for the slide to inherit.
    let bytes = with_master_background(&bytes, background);
    let imported = kernova_pptx::import(&bytes).unwrap();
    let pres = imported.presentation;
    let slide = &pres.slides()[0];
    // The master's background is the theme's, which the slide takes.
    let background = kernova_slides::Fill::Solid(Color::theme(ThemeSlot::Background2));
    assert_eq!(slide.background, None);
    assert_eq!(pres.background_of(slide), background);
    let theme = pres.theme();
    assert_eq!(theme.background, Some(background));
    let looks = |color: Option<Color>| color.unwrap().to_hex();
    let slot = |color: Option<Color>| color.unwrap().theme_color().map(|color| color.slot);
    assert_eq!(looks(pres.background_of(slide).color()), "EEEEEE");
    assert_eq!((theme.name.as_str(), theme.dark), ("t", false));
    assert_eq!(theme.accent1(), Color::rgb(0xAA, 0, 0));
    assert_eq!(theme.colors.light1, Color::rgb(0xFA, 0xFA, 0xFA));
    assert_eq!(theme.fonts.heading.latin, "Georgia");
    assert_eq!(theme.fonts.heading.east_asian, "黑体");
    assert_eq!(theme.fonts.body.latin, "Verdana");
    let ShapeKind::Geometry(styled) = &slide.shapes[0].kind else {
        panic!()
    };
    assert_eq!(looks(styled.fill.color()), "550000");
    let outline = styled.outline.as_ref().unwrap();
    assert_eq!(outline.width, 2222);
    assert_eq!(looks(outline.color()), "00AA00");
    let runs = &styled.text.paragraphs[0].runs;
    // Colours and fonts of the theme are known by their names.
    let fonts = |run: &kernova_slides::TextRun| {
        [&run.format.font, &run.format.font_east_asian].map(|font| font.clone().unwrap())
    };
    assert_eq!(looks(runs[0].format.color), "FAFAFA");
    assert_eq!(slot(runs[0].format.color), Some(ThemeSlot::Light1));
    assert_eq!(fonts(&runs[0]), ["+mj-lt", "+mj-ea"]);
    assert_eq!(looks(runs[1].format.color), "222222");
    assert_eq!(fonts(&runs[1]), ["+mn-lt", "+mn-ea"]);
    let ShapeKind::Geometry(line) = &slide.shapes[1].kind else {
        panic!()
    };
    assert_eq!(line.preset, "straightConnector1");
    assert!(line.fill.is_none());
    let outline = line.outline.as_ref().unwrap();
    assert_eq!(outline.width, 5000);
    assert_eq!(looks(outline.color()), "00AA00");
    assert_eq!(outline.dash, kernova_slides::Dash::SystemDot);
    assert_eq!(outline.tail, kernova_slides::LineEndKind::Stealth.into());
}

/// The package with the master's `p:cSld` starting with a background.
fn with_master_background(bytes: &[u8], background: &str) -> Vec<u8> {
    let parts = common::unzip(bytes);
    let changed: Vec<(String, Vec<u8>)> = parts
        .into_iter()
        .map(|(name, content)| {
            if name == "ppt/slideMasters/slideMaster1.xml" {
                let xml = String::from_utf8(content).unwrap();
                let xml = xml.replacen("<p:cSld>", &format!("<p:cSld>{background}"), 1);
                (name, xml.into_bytes())
            } else {
                (name, content)
            }
        })
        .collect();
    let refs: Vec<(&str, &[u8])> = changed
        .iter()
        .map(|(n, c)| (n.as_str(), c.as_slice()))
        .collect();
    common::package(&refs)
}

#[test]
fn alternate_content_takes_the_fallback() {
    let alternate = format!(
        r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="p14">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>"#,
        sp(2, "", &xfrm(0, 0, 1, 1), "choice"),
        sp(3, "", &xfrm(0, 0, 1, 1), "fallback"),
    );
    let only_choice = format!(
        r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="p14">{}</mc:Choice></mc:AlternateContent>"#,
        sp(4, "", &xfrm(0, 0, 1, 1), "only choice"),
    );
    let slide = format!("{alternate}{only_choice}");
    let (pres, _) = import(&[&slide], "", "", None);
    let texts: Vec<String> = pres.slides()[0]
        .shapes
        .iter()
        .map(|s| s.plain_text())
        .collect();
    assert_eq!(texts, ["fallback", "only choice"]);
}

#[test]
fn pictures_are_read_once_and_cropped() {
    let picture = |id: u32, rel: &str| {
        format!(
            r#"<p:pic><p:nvPicPr><p:cNvPr id="{id}" name="p{id}"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="{rel}"/><a:srcRect l="10000" t="-5000" r="25%"/></p:blipFill><p:spPr>{}</p:spPr></p:pic>"#,
            xfrm(0, 0, 100, 100)
        )
    };
    let mut slide = String::new();
    for id in 0..200 {
        slide.push_str(&picture(id, "rIdImg"));
    }
    slide.push_str(&picture(500, "rIdMissing"));
    slide.push_str(&picture(501, "rIdOut"));
    slide.push_str(&picture(502, "rIdNope"));
    let bytes = deck(&[&slide, &slide], "", "", None);
    let imported = kernova_pptx::import(&bytes).unwrap();
    let pres = imported.presentation;
    // The picture, and the card that stands for the three that are not
    // there.
    assert_eq!(pres.images().len(), 2);
    assert_eq!(pres.slides()[0].shapes.len(), 203);
    assert_eq!(pres.slides()[1].shapes.len(), 203);
    let ShapeKind::Picture(picture) = &pres.slides()[0].shapes[0].kind else {
        panic!()
    };
    assert_eq!(
        (
            picture.crop.left,
            picture.crop.top,
            picture.crop.right,
            picture.crop.bottom
        ),
        (0.1, -0.05, 0.25, 0.0)
    );
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert_eq!(imported.kept, ["无法显示的图片（如 EMF、WMF） 6 张"]);
}
