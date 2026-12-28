//! Writing a presentation as a PPTX package.

pub(crate) mod slide;
pub(crate) mod template;

use crate::package::PackageWriter;
use crate::vocab::*;
use crate::xml::Writer;
use crate::{FileKind, PptxError};
use kernova_ooxml::shapes::Spelled;
use kernova_slides::{ImageId, Layout, Presentation};
use slide::SlideRels;
use std::collections::BTreeMap;
use template::MASTER_ID;

/// The first id of `p:sldIdLst`; PowerPoint wants at least 256.
const FIRST_SLIDE_ID: usize = 256;

pub(crate) fn export(pres: &Presentation, kind: FileKind) -> Result<Vec<u8>, PptxError> {
    let pres = pres.without_unused();
    let size = pres.slide_size();
    // Each picture is one part, however many slides show it.
    let media: BTreeMap<ImageId, String> = pres
        .images()
        .iter()
        .zip(1..)
        .map(|((id, image), n)| (*id, format!("media/image{n}.{}", image.format.extension())))
        .collect();
    let has_notes = pres.slides().iter().any(|slide| !slide.notes.is_empty());

    let mut package = PackageWriter::new();
    package.add(
        "[Content_Types].xml",
        &content_types(&pres, kind, has_notes),
    )?;
    package.add("_rels/.rels", &package_rels())?;
    package.add("docProps/core.xml", &core_properties(&pres))?;
    package.add("docProps/app.xml", &app_properties(&pres))?;
    package.add("ppt/presentation.xml", &presentation_part(&pres, has_notes))?;
    package.add(
        "ppt/_rels/presentation.xml.rels",
        &presentation_rels(&pres, has_notes),
    )?;
    package.add("ppt/presProps.xml", &template::presentation_props())?;
    package.add("ppt/viewProps.xml", &template::view_props())?;
    package.add("ppt/tableStyles.xml", &template::table_styles())?;
    let theme = pres.theme();
    package.add("ppt/theme/theme1.xml", &template::theme(theme, &theme.name))?;
    // The master has the theme's background.
    let mut master_rels = SlideRels::from(Layout::ALL.len() + 2);
    let background = theme.background.as_ref().map(|background| {
        let mut w = Writer::fragment();
        slide::background_fill(&mut w, &pres, background, &mut master_rels, &Spelled::of);
        w
    });
    package.add(
        "ppt/slideMasters/slideMaster1.xml",
        &template::slide_master(size, theme, background),
    )?;
    let master_images = master_rels.images.iter().filter_map(|(image, id)| {
        let part = media.get(image)?;
        Some((id.clone(), REL_IMAGE, format!("../{part}"), false))
    });
    let layout_rels: Vec<(String, &str, String, bool)> = Layout::ALL
        .iter()
        .enumerate()
        .map(|(n, layout)| {
            (
                format!("rId{}", n + 1),
                REL_SLIDE_LAYOUT,
                format!("../{}", template::layout_part(*layout)),
                false,
            )
        })
        .chain([(
            format!("rId{}", Layout::ALL.len() + 1),
            REL_THEME,
            "../theme/theme1.xml".to_owned(),
            false,
        )])
        .chain(master_images)
        .collect();
    package.add(
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        &relationships(&layout_rels),
    )?;
    for layout in Layout::ALL {
        let part = template::layout_part(layout);
        package.add(
            &format!("ppt/{part}"),
            &template::slide_layout(layout, size),
        )?;
        let name = part.trim_start_matches("slideLayouts/");
        package.add(
            &format!("ppt/slideLayouts/_rels/{name}.rels"),
            &relationships(&[(
                "rId1".to_owned(),
                REL_SLIDE_MASTER,
                "../slideMasters/slideMaster1.xml".to_owned(),
                false,
            )]),
        )?;
    }
    if has_notes {
        package.add(
            "ppt/notesMasters/notesMaster1.xml",
            &template::notes_master(),
        )?;
        package.add(
            "ppt/notesMasters/_rels/notesMaster1.xml.rels",
            &relationships(&[(
                "rId1".to_owned(),
                REL_THEME,
                "../theme/theme2.xml".to_owned(),
                false,
            )]),
        )?;
        package.add(
            "ppt/theme/theme2.xml",
            &template::theme(&kernova_slides::Theme::default(), "Kernova Notes"),
        )?;
    }

    for (index, slide) in pres.slides().iter().enumerate() {
        let n = index + 1;
        // `rId1` is the layout and `rId2` the notes slide.
        let mut rels = SlideRels::from(3);
        let xml = slide::slide_part(&pres, slide, &mut rels);
        package.add(&format!("ppt/slides/slide{n}.xml"), &xml)?;
        let mut list = vec![(
            "rId1".to_owned(),
            REL_SLIDE_LAYOUT,
            format!("../{}", template::layout_part(slide.layout)),
            false,
        )];
        if !slide.notes.is_empty() {
            list.push((
                "rId2".to_owned(),
                REL_NOTES_SLIDE,
                format!("../notesSlides/notesSlide{n}.xml"),
                false,
            ));
            package.add(
                &format!("ppt/notesSlides/notesSlide{n}.xml"),
                &slide::notes_part(&slide.notes),
            )?;
            package.add(
                &format!("ppt/notesSlides/_rels/notesSlide{n}.xml.rels"),
                &relationships(&[
                    (
                        "rId1".to_owned(),
                        REL_NOTES_MASTER,
                        "../notesMasters/notesMaster1.xml".to_owned(),
                        false,
                    ),
                    (
                        "rId2".to_owned(),
                        REL_SLIDE,
                        format!("../slides/slide{n}.xml"),
                        false,
                    ),
                ]),
            )?;
        }
        for (image, id) in &rels.images {
            if let Some(part) = media.get(image) {
                list.push((id.clone(), REL_IMAGE, format!("../{part}"), false));
            }
        }
        for (id, target) in &rels.links {
            list.push((
                id.clone(),
                REL_HYPERLINK,
                crate::units::encode_uri(target),
                true,
            ));
        }
        package.add(
            &format!("ppt/slides/_rels/slide{n}.xml.rels"),
            &relationships(&list),
        )?;
    }
    for (id, part) in &media {
        if let Some(image) = pres.image(*id) {
            package.add_stored(&format!("ppt/{part}"), &image.bytes)?;
        }
    }
    let bytes = package.finish()?;
    if !crate::native::needed(&pres) {
        return Ok(bytes);
    }
    let mut editor = kernova_ooxml::edit::Editor::open(&bytes)?;
    crate::native::write(&mut editor, &pres, "ppt/presentation.xml")?;
    Ok(editor.finish()?.bytes)
}

fn relationships(rels: &[(String, &str, String, bool)]) -> String {
    let mut w = Writer::new();
    w.open("Relationships", &[("xmlns", NS_RELS)]);
    for (id, kind, target, external) in rels {
        let mut attrs = vec![
            ("Id", id.as_str()),
            ("Type", *kind),
            ("Target", target.as_str()),
        ];
        if *external {
            attrs.push(("TargetMode", "External"));
        }
        w.empty("Relationship", &attrs);
    }
    w.close("Relationships");
    w.finish()
}

fn content_types(pres: &Presentation, kind: FileKind, has_notes: bool) -> String {
    let mut w = Writer::new();
    w.open("Types", &[("xmlns", NS_CONTENT_TYPES)]);
    let formats: BTreeMap<&str, &str> = pres
        .images()
        .values()
        .map(|image| (image.format.extension(), image.format.mime_type()))
        .collect();
    for (extension, content_type) in formats {
        w.empty(
            "Default",
            &[("Extension", extension), ("ContentType", content_type)],
        );
    }
    w.empty(
        "Default",
        &[("Extension", "rels"), ("ContentType", CT_RELS)],
    );
    w.empty(
        "Default",
        &[("Extension", "xml"), ("ContentType", "application/xml")],
    );
    let mut parts: Vec<(String, &str)> = vec![
        ("/ppt/presentation.xml".into(), kind.content_type()),
        ("/ppt/slideMasters/slideMaster1.xml".into(), CT_SLIDE_MASTER),
        ("/ppt/presProps.xml".into(), CT_PRES_PROPS),
        ("/ppt/viewProps.xml".into(), CT_VIEW_PROPS),
        ("/ppt/tableStyles.xml".into(), CT_TABLE_STYLES),
        ("/ppt/theme/theme1.xml".into(), CT_THEME),
        ("/docProps/core.xml".into(), CT_CORE),
        ("/docProps/app.xml".into(), CT_EXTENDED),
    ];
    for layout in Layout::ALL {
        parts.push((
            format!("/ppt/{}", template::layout_part(layout)),
            CT_SLIDE_LAYOUT,
        ));
    }
    if has_notes {
        parts.push(("/ppt/notesMasters/notesMaster1.xml".into(), CT_NOTES_MASTER));
        parts.push(("/ppt/theme/theme2.xml".into(), CT_THEME));
    }
    for (index, slide) in pres.slides().iter().enumerate() {
        let n = index + 1;
        parts.push((format!("/ppt/slides/slide{n}.xml"), CT_SLIDE));
        if !slide.notes.is_empty() {
            parts.push((
                format!("/ppt/notesSlides/notesSlide{n}.xml"),
                CT_NOTES_SLIDE,
            ));
        }
    }
    for (part, content_type) in &parts {
        w.empty(
            "Override",
            &[("PartName", part.as_str()), ("ContentType", content_type)],
        );
    }
    w.close("Types");
    w.finish()
}

fn package_rels() -> String {
    relationships(&[
        (
            "rId1".to_owned(),
            REL_OFFICE_DOCUMENT,
            "ppt/presentation.xml".to_owned(),
            false,
        ),
        (
            "rId2".to_owned(),
            REL_CORE,
            "docProps/core.xml".to_owned(),
            false,
        ),
        (
            "rId3".to_owned(),
            REL_EXTENDED,
            "docProps/app.xml".to_owned(),
            false,
        ),
    ])
}

/// Relationship ids of the presentation part: the master is `rId1`, the
/// slides follow, then the other parts.
fn presentation_rels(pres: &Presentation, has_notes: bool) -> String {
    let slides = pres.slides().len();
    let mut rels = vec![(
        "rId1".to_owned(),
        REL_SLIDE_MASTER,
        "slideMasters/slideMaster1.xml".to_owned(),
        false,
    )];
    for n in 1..=slides {
        rels.push((
            format!("rId{}", n + 1),
            REL_SLIDE,
            format!("slides/slide{n}.xml"),
            false,
        ));
    }
    let next = slides + 2;
    for (offset, (kind, target)) in [
        (REL_PRES_PROPS, "presProps.xml"),
        (REL_VIEW_PROPS, "viewProps.xml"),
        (REL_THEME, "theme/theme1.xml"),
        (REL_TABLE_STYLES, "tableStyles.xml"),
    ]
    .into_iter()
    .enumerate()
    {
        rels.push((
            format!("rId{}", next + offset),
            kind,
            target.to_owned(),
            false,
        ));
    }
    if has_notes {
        rels.push((
            format!("rId{}", next + 4),
            REL_NOTES_MASTER,
            "notesMasters/notesMaster1.xml".to_owned(),
            false,
        ));
    }
    relationships(&rels)
}

fn presentation_part(pres: &Presentation, has_notes: bool) -> String {
    let slides = pres.slides().len();
    let mut w = Writer::new();
    let mut attrs = template::root_namespaces().to_vec();
    attrs.push(("saveSubsetFonts", "1"));
    w.open("p:presentation", &attrs);
    w.open("p:sldMasterIdLst", &[]);
    w.empty(
        "p:sldMasterId",
        &[("id", &MASTER_ID.to_string()), ("r:id", "rId1")],
    );
    w.close("p:sldMasterIdLst");
    if has_notes {
        let id = format!("rId{}", slides + 6);
        w.open("p:notesMasterIdLst", &[]);
        w.empty("p:notesMasterId", &[("r:id", &id)]);
        w.close("p:notesMasterIdLst");
    }
    if slides > 0 {
        w.open("p:sldIdLst", &[]);
        for n in 0..slides {
            let id = (FIRST_SLIDE_ID + n).to_string();
            let rid = format!("rId{}", n + 2);
            w.empty("p:sldId", &[("id", &id), ("r:id", &rid)]);
        }
        w.close("p:sldIdLst");
    }
    let size = pres.slide_size();
    let (cx, cy) = (size.width.to_string(), size.height.to_string());
    w.empty("p:sldSz", &[("cx", &cx), ("cy", &cy)]);
    w.empty("p:notesSz", &[("cx", "6858000"), ("cy", "9144000")]);
    template::default_text_style(&mut w);
    w.close("p:presentation");
    w.finish()
}

fn core_properties(pres: &Presentation) -> String {
    let meta = pres.meta();
    let mut w = Writer::new();
    w.open(
        "cp:coreProperties",
        &[
            ("xmlns:cp", NS_CORE),
            ("xmlns:dc", NS_DC),
            ("xmlns:dcterms", NS_DCTERMS),
            ("xmlns:xsi", NS_XSI),
        ],
    );
    let fields = [
        ("dc:title", &meta.title),
        ("dc:subject", &meta.subject),
        ("dc:creator", &meta.author),
        ("cp:keywords", &meta.keywords),
        ("dc:description", &meta.description),
    ];
    for (name, value) in fields {
        if let Some(value) = value {
            w.text_element(name, &[], value);
        }
    }
    w.close("cp:coreProperties");
    w.finish()
}

fn app_properties(pres: &Presentation) -> String {
    let slides = pres.slides();
    let count = |f: fn(&kernova_slides::Slide) -> bool| slides.iter().filter(|s| f(s)).count();
    let mut w = Writer::new();
    w.open("Properties", &[("xmlns", NS_EXTENDED)]);
    w.text_element("Application", &[], "Kernova");
    w.text_element("Slides", &[], &slides.len().to_string());
    w.text_element("Notes", &[], &count(|s| !s.notes.is_empty()).to_string());
    w.text_element("HiddenSlides", &[], &count(|s| s.hidden).to_string());
    w.close("Properties");
    w.finish()
}
