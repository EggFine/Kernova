//! Importing files written by other programs.

use kernova_pptx::ImportedPresentation;
use kernova_slides::{Color, Fill, Frame, Layout, Presentation, ShapeKind, ThemeSlot};

fn fixture(name: &str) -> ImportedPresentation {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    kernova_pptx::import(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// A line for each shape, for reading a presentation at a glance.
fn describe(pres: &Presentation) -> String {
    let mut out = String::new();
    for slide in pres.slides() {
        out.push_str(&format!(
            "{} {:?} hidden={} bg={:?} notes={:?}\n",
            slide.id, slide.layout, slide.hidden, slide.background, slide.notes
        ));
        for shape in &slide.shapes {
            let kind = match &shape.kind {
                ShapeKind::Geometry(g) => format!(
                    "{} fill={:?} line={:?}",
                    g.preset,
                    g.fill.color().map(Color::to_hex),
                    g.outline
                        .as_ref()
                        .map(|o| (o.color().map(Color::to_hex), o.width))
                ),
                ShapeKind::Picture(p) => format!("picture {} {:?}", p.image, p.crop),
                ShapeKind::Table(t) => format!("table {}x{}", t.rows.len(), t.columns.len()),
            };
            out.push_str(&format!(
                "  {} {:?} {:?} {:?} {kind} text={:?}\n",
                shape.id,
                shape.name,
                shape.placeholder,
                (
                    shape.frame.x,
                    shape.frame.y,
                    shape.frame.width,
                    shape.frame.height,
                    shape.frame.rotation
                ),
                shape.plain_text()
            ));
        }
    }
    out
}

fn geometry(shape: &kernova_slides::Shape) -> &kernova_slides::Geometry {
    match &shape.kind {
        ShapeKind::Geometry(geometry) => geometry,
        other => panic!("{} is {other:?}", shape.name),
    }
}

/// `python-pptx-sample.pptx` was made with python-pptx 1.0.2 and its
/// default template (4:3, the Office 2007 theme): a title slide whose
/// placeholders have no frames of their own, a bulleted slide with a
/// hyperlink, a slide of shapes styled through the theme (a rounded
/// rectangle turned 30°, an oval, a connector, a picture, a group of two
/// rectangles, a text box and a 2×3 table with merged cells), and a
/// hidden slide with a solid background. The first slide has notes.
#[test]
fn python_pptx_sample() {
    let imported = fixture("python-pptx-sample.pptx");
    assert_eq!(
        imported.warnings,
        ["组合里的形状在这里各是各的，存回去还是组合。"]
    );
    let pres = imported.presentation;
    assert_eq!(pres.slide_size(), kernova_slides::SlideSize::STANDARD);
    assert_eq!(pres.meta().title.as_deref(), Some("Fixture deck"));
    assert_eq!(pres.meta().author.as_deref(), Some("python-pptx"));
    let slides = pres.slides();
    assert_eq!(slides.len(), 4);
    let layouts: Vec<Layout> = slides.iter().map(|s| s.layout).collect();
    assert_eq!(
        layouts,
        [
            Layout::Title,
            Layout::TitleAndContent,
            Layout::Blank,
            Layout::TitleOnly
        ]
    );

    // Placeholders without frames take the layout's, or through a layout
    // without them, the master's.
    let title = &slides[0].shapes[0];
    assert_eq!(
        title.frame,
        Frame::new(685_800, 2_130_425, 7_772_400, 1_470_025)
    );
    assert_eq!(slides[0].title().as_deref(), Some("季度报告"));
    // The text keeps the look the file's master gave it where Kernova's
    // master would give another: its title's 44 points (Kernova's title
    // slide has 60), centred titles, and the body's sizes and dashes for
    // second-level bullets. Its fonts are the theme's.
    let format = &geometry(title).text.paragraphs[0].runs[0].format;
    assert_eq!(format.size, Some(44.0));
    assert_eq!((&format.font, &format.font_east_asian), (&None, &None));
    let fonts = &pres.theme().fonts;
    assert_eq!(fonts.heading.latin, "Calibri");
    assert_eq!(fonts.heading.east_asian, "宋体");
    let agenda = &geometry(&slides[1].shapes[0]).text.paragraphs[0];
    assert_eq!(agenda.alignment, Some(kernova_slides::Alignment::Center));
    assert_eq!(agenda.runs[0].format.size, None);
    assert_eq!(slides[0].notes, "开场白\nSecond line");
    let body = &slides[1].shapes[1];
    assert_eq!(
        body.frame,
        Frame::new(457_200, 1_600_200, 8_229_600, 4_525_963)
    );
    let paragraphs = &geometry(body).text.paragraphs;
    assert_eq!(paragraphs[1].level, 1);
    assert_eq!(
        paragraphs[1].bullet,
        Some(kernova_slides::Bullet::Char {
            char: "–".into(),
            font: Some("Arial".into())
        })
    );
    assert_eq!(paragraphs[0].runs[0].format.size, Some(32.0));
    let runs = &paragraphs[2].runs;
    assert_eq!(runs[0].format.bold, Some(true));
    assert_eq!(runs[0].format.size, Some(20.0));
    assert_eq!(runs[0].format.color, Some(Color::rgb(0xC0, 0, 0)));
    // Characters a URI cannot hold are escaped, as Kernova writes links.
    assert_eq!(
        runs[1].format.link.as_deref(),
        Some("https://example.com/a%20b")
    );

    // Shapes styled through the theme get its colours.
    let shapes = &slides[2].shapes;
    let names: Vec<&str> = shapes.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Rounded Rectangle 1",
            "Oval 2",
            "Connector 3",
            "Picture 4",
            "Rectangle 6",
            "Rectangle 7",
            "TextBox 8",
            "Table 9"
        ]
    );
    let rounded = geometry(&shapes[0]);
    assert_eq!(shapes[0].frame.rotation, 30.0);
    assert_eq!(rounded.preset, "roundRect");
    assert_eq!(rounded.fill.color(), Some(Color::rgb(0x11, 0x22, 0x33)));
    assert_eq!(rounded.outline.as_ref().unwrap().width, 25_400);
    // The style's font colour, white, for text that sets none.
    let palette = pres.theme().palette();
    let accent = Color::theme(ThemeSlot::Accent1).resolved(&palette);
    assert_eq!(accent.to_hex(), "4F81BD");
    let white = Some(Color::theme(ThemeSlot::Light1));
    assert_eq!(rounded.text.paragraphs[0].runs[0].format.color, white);
    let oval = geometry(&shapes[1]);
    assert_eq!(oval.preset, "ellipse");
    let line = oval.outline.as_ref().unwrap().color().unwrap();
    assert_eq!(line.theme_color().unwrap().slot, ThemeSlot::Accent1);
    let connector = geometry(&shapes[2]);
    assert_eq!(
        (connector.preset.as_str(), connector.fill.is_none()),
        ("line", true)
    );
    assert_eq!(connector.outline.as_ref().unwrap().width, 25_400);
    let ShapeKind::Picture(picture) = &shapes[3].kind else {
        panic!()
    };
    let image = pres.image(picture.image).unwrap();
    assert_eq!((image.width, image.height), (40, 20));
    // The group's rectangles keep their places.
    assert_eq!(
        shapes[4].frame,
        Frame::new(457_200, 4_572_000, 914_400, 457_200)
    );
    assert_eq!(shapes[4].plain_text(), "in group");
    let text_box = geometry(&shapes[6]);
    assert!(text_box.text_box && !text_box.text.wrap);
    assert_eq!(
        text_box.text.paragraphs[0].alignment,
        Some(kernova_slides::Alignment::Right)
    );
    let ShapeKind::Table(table) = &shapes[7].kind else {
        panic!()
    };
    assert_eq!((table.rows.len(), table.columns.len()), (2, 3));
    assert_eq!(table.rows[1].cells[0].column_span, 2);
    assert_eq!(
        table.style.as_deref(),
        Some(kernova_slides::DEFAULT_TABLE_STYLE)
    );
    assert!(table.first_row && table.band_rows);
    assert_eq!(shapes[7].plain_text(), "A1\t\t\n\tC2");

    assert!(slides[3].hidden);
    assert_eq!(
        slides[3].background,
        Some(Color::rgb(0x20, 0x40, 0x60).into())
    );

    // It all survives Kernova's own round trip.
    let bytes = kernova_pptx::export(&pres).unwrap();
    if let Ok(dir) = std::env::var("KERNOVA_PPTX_OUT") {
        std::fs::write(format!("{dir}/python-pptx-sample-again.pptx"), &bytes).unwrap();
    }
    let again = kernova_pptx::import(&bytes).unwrap();
    assert_eq!(again.presentation, pres);
}

/// `libreoffice-resaved.pptx` is `python-pptx-sample.pptx` opened in
/// LibreOffice Impress 24.2, saved as ODF and then as PPTX: LibreOffice
/// writes every placeholder's frame and every run's formatting out, writes
/// the theme's gradients and shadows into the shapes, and gives every slide
/// an empty transition.
#[test]
fn libreoffice_resaved() {
    let imported = fixture("libreoffice-resaved.pptx");
    assert_eq!(
        imported.warnings,
        [
            "组合里的形状在这里各是各的，存回去还是组合。",
            "表格单元格各自的边框先显示成表格样式的边框。"
        ]
    );
    // LibreOffice's empty transitions are no animation.
    assert!(
        !imported.kept.iter().any(|w| w.contains("切换")),
        "{:?}",
        imported.kept
    );
    let pres = imported.presentation;
    let slides = pres.slides();
    assert_eq!(slides.len(), 4);
    let titles: Vec<Option<String>> = slides.iter().map(|s| s.title()).collect();
    assert_eq!(
        titles,
        [
            Some("季度报告".to_owned()),
            Some("Agenda".to_owned()),
            None,
            Some("Hidden".to_owned())
        ]
    );
    assert_eq!(slides[0].notes, "开场白\nSecond line");
    assert!(slides[3].hidden);
    assert_eq!(
        slides[3].background,
        Some(Color::rgb(0x20, 0x40, 0x60).into())
    );
    let body = geometry(&slides[1].shapes[1]);
    let runs = &body.text.paragraphs[2].runs;
    assert_eq!(runs[0].format.bold, Some(true));
    assert_eq!(runs[0].format.size, Some(20.0));
    assert_eq!(
        runs[1].format.link.as_deref(),
        Some("https://example.com/a%20b")
    );
    // The rounded rectangle keeps its corner and its turn.
    let rounded = &slides[2].shapes[0];
    assert_eq!(rounded.frame.rotation, 30.0);
    assert_eq!(geometry(rounded).adjustments[0].value, 16_667);
    // The gradient and the shadow the theme gave the oval.
    let oval = geometry(&slides[2].shapes[1]);
    let Fill::Gradient(gradient) = &oval.fill else {
        panic!("{:?}", oval.fill)
    };
    assert_eq!(gradient.stops[0].color, Color::rgb(0x3E, 0x7F, 0xCC));
    assert!(oval.effects.shadow.is_some());
    assert!(matches!(slides[2].shapes[3].kind, ShapeKind::Picture(_)));
    let ShapeKind::Table(table) = &slides[2].shapes[7].kind else {
        panic!()
    };
    assert_eq!(table.rows[1].cells[0].column_span, 2);
    assert_eq!(slides[2].shapes[7].plain_text(), "A1\t\t\n\tC2");
    let again = kernova_pptx::import(&kernova_pptx::export(&pres).unwrap()).unwrap();
    assert_eq!(again.presentation, pres);
}

/// Prints what a file given in `KERNOVA_PPTX_IN` imports as.
#[test]
#[ignore]
fn dump() {
    let path = std::env::var("KERNOVA_PPTX_IN").unwrap();
    let imported = kernova_pptx::import(&std::fs::read(path).unwrap()).unwrap();
    println!("{:?}", imported.warnings);
    println!("{}", describe(&imported.presentation));
    for slide in imported.presentation.slides() {
        for shape in &slide.shapes {
            if let Some(text) = shape.text() {
                for p in &text.paragraphs {
                    println!(
                        "{} {:?} {:?} lvl={} {:?}",
                        shape.id, p.alignment, p.bullet, p.level, p.runs
                    );
                }
            }
        }
    }
}
