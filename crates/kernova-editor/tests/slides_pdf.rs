//! Writing presentations as PDF, and reading the PDF back to check its
//! pages and text. These use the platform's real text system, so that text
//! is shaped in the installed fonts as the app shapes it.

use gpui_kit::{TextSystem, WindowTextSystem};
use kernova_editor::fonts::FontBook;
use kernova_editor::slides_pdf::export_presentation_pdf;
use kernova_editor::text_box::{BoxParagraph, BoxRun, BoxStyle, layout_text_box};
use kernova_slides::{
    Adjustment, Alignment, Bullet, Color, Crop, Dash, Frame, Geometry, ImageData, ImageFormat,
    Layout, LineEndKind, Outline, Picture, Placeholder, PlaceholderKind, Presentation, RunFormat,
    Shape, ShapeId, ShapeKind, Slide, SlideId, Table, TextBody, TextParagraph, TextRun,
    VerticalAnchor,
};
use std::sync::Arc;

fn text_system() -> (WindowTextSystem, FontBook) {
    let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(
        gpui_kit::platform::current_text_system(),
    )));
    let fonts = FontBook::new(text_system.all_font_names());
    (text_system, fonts)
}

/// The text of a PDF without its white space, for looking for words in.
fn pdf_text(bytes: &[u8]) -> String {
    let imported = kernova_pdf::import(bytes).expect("the PDF reads back");
    imported
        .document
        .plain_text()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect()
}

fn squeeze(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_whitespace()).collect()
}

fn pptx_fixture(name: &str) -> Presentation {
    let path = format!(
        "{}/../kernova-pptx/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    kernova_pptx::import(&bytes).unwrap().presentation
}

#[test]
fn imported_presentations_print_one_page_per_slide_shown() {
    let (text_system, fonts) = text_system();
    for name in ["python-pptx-sample.pptx", "libreoffice-resaved.pptx"] {
        let presentation = pptx_fixture(name);
        let shown = presentation.slides().iter().filter(|s| !s.hidden).count();
        let pdf = export_presentation_pdf(&presentation, &fonts, &text_system).unwrap();
        assert_eq!(pdf.pages, shown, "{name}");
        let imported = kernova_pdf::import(&pdf.bytes).unwrap();
        // One page each, at the slide's size: 10 by 7.5 inches.
        let page = imported.document.page();
        assert_eq!(
            (page.width.round(), page.height.round()),
            (720.0, 540.0),
            "{name}"
        );
        let breaks = imported
            .document
            .paragraphs()
            .filter(|(_, p)| p.props.page_break_before == Some(true))
            .count();
        assert_eq!(breaks + 1, shown, "{name}");

        let text = pdf_text(&pdf.bytes);
        for slide in presentation.slides() {
            // Each paragraph's text, whole; bullets come between them.
            let paragraphs = slide
                .shapes
                .iter()
                .flat_map(|shape| shape.text_bodies())
                .flat_map(|body| body.paragraphs.iter());
            for paragraph in paragraphs {
                let words = squeeze(&paragraph.text());
                if words.is_empty() {
                    continue;
                }
                if slide.hidden {
                    assert!(!text.contains(&words), "{name}: {words}");
                } else {
                    assert!(text.contains(&words), "{name}: {words:?} not in {text:?}");
                }
            }
            if !slide.notes.trim().is_empty() {
                assert!(
                    !text.contains(&squeeze(&slide.notes)),
                    "{name}: notes printed"
                );
            }
        }
    }
}

fn shape(id: u64, frame: Frame, kind: ShapeKind) -> Shape {
    Shape::new(ShapeId(id), format!("Shape {id}"), frame, kind)
}

fn inches(x: f64, y: f64, width: f64, height: f64) -> Frame {
    let emu = |inches: f64| (inches * 914_400.0) as i64;
    Frame::new(emu(x), emu(y), emu(width), emu(height))
}

fn text_shape(id: u64, frame: Frame, text: &str) -> Shape {
    shape(
        id,
        frame,
        ShapeKind::Geometry(Geometry {
            text: TextBody::from_text(text),
            ..Geometry::default()
        }),
    )
}

/// A 2 by 2 BMP: red, green, blue and white.
fn bmp() -> ImageData {
    let mut bytes = Vec::new();
    let pixels: [[u8; 3]; 4] = [[0, 0, 255], [255, 255, 255], [0, 0, 255], [0, 255, 0]];
    let row = 2 * 3 + 2;
    let size = 54 + row * 2;
    bytes.extend(b"BM");
    bytes.extend((size as u32).to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(54u32.to_le_bytes());
    bytes.extend(40u32.to_le_bytes());
    bytes.extend(2i32.to_le_bytes());
    bytes.extend(2i32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(24u16.to_le_bytes());
    bytes.extend([0; 24]);
    for pair in pixels.chunks(2) {
        for pixel in pair {
            bytes.extend(pixel);
        }
        bytes.extend([0, 0]);
    }
    ImageData {
        figure: None,
        editing: None,
        format: ImageFormat::Bmp,
        width: 2,
        height: 2,
        bytes: bytes.into(),
    }
}

/// A presentation with one of everything that is drawn.
fn showcase() -> Presentation {
    let mut builder = Presentation::builder();
    let image = builder.add_image(bmp());

    let mut title = text_shape(2, inches(0.5, 0.3, 9.0, 1.2), "季度报告：Kernova 演示");
    title.placeholder = Some(Placeholder {
        kind: PlaceholderKind::Title,
        index: 0,
    });
    let mut body = text_shape(
        3,
        inches(0.5, 1.6, 4.5, 3.0),
        "第一点：中文会在任意两个字之间折行，所以这一行很长也能放下\nSecond point in English, long enough to wrap",
    );
    body.placeholder = Some(Placeholder {
        kind: PlaceholderKind::Object,
        index: 1,
    });
    if let Some(text) = body.text_mut() {
        text.paragraphs[1].level = 1;
        text.paragraphs.push(TextParagraph {
            runs: vec![TextRun {
                text: "Numbered".into(),
                format: RunFormat {
                    bold: Some(true),
                    color: Some(Color::rgb(0xC0, 0, 0)),
                    ..RunFormat::default()
                },
                field: None,
            }],
            bullet: Some(Bullet::numbered()),
            ..TextParagraph::default()
        });
    }
    let ellipse = shape(
        4,
        inches(5.5, 1.6, 2.0, 1.2),
        ShapeKind::Geometry(Geometry {
            preset: "ellipse".into(),
            fill: Color::rgb(0x44, 0x72, 0xC4).into(),
            outline: Some(Outline::new(Color::BLACK, 12_700)),
            text: TextBody {
                anchor: Some(VerticalAnchor::Middle),
                ..TextBody::from_text("椭圆")
            },
            ..Geometry::default()
        }),
    );
    let mut rounded = shape(
        5,
        inches(7.8, 1.6, 1.8, 1.0),
        ShapeKind::Geometry(Geometry {
            preset: "roundRect".into(),
            adjustments: vec![Adjustment {
                name: "adj".into(),
                value: 30_000,
            }],
            fill: Color::rgb(0xED, 0x7D, 0x31).into(),
            outline: Some(Outline {
                dash: Dash::Dash,
                ..Outline::new(Color::rgb(0x40, 0x40, 0x40), 25_400)
            }),
            text: TextBody::from_text("Turned"),
            ..Geometry::default()
        }),
    );
    rounded.frame.rotation = 30.0;
    rounded.frame.flip_h = true;
    let arrow = shape(
        6,
        inches(5.5, 3.2, 2.0, 0.8),
        ShapeKind::Geometry(Geometry {
            preset: "straightConnector1".into(),
            outline: Some(Outline {
                tail: LineEndKind::Triangle.into(),
                ..Outline::new(Color::rgb(0x70, 0xAD, 0x47), 38_100)
            }),
            ..Geometry::default()
        }),
    );
    let triangle = shape(
        7,
        inches(7.8, 3.0, 1.2, 1.0),
        ShapeKind::Geometry(Geometry {
            preset: "triangle".into(),
            fill: Color::rgb(0xFF, 0xC0, 0).into(),
            ..Geometry::default()
        }),
    );
    let picture = shape(
        8,
        inches(0.5, 4.8, 1.5, 1.5),
        ShapeKind::Picture(Picture {
            crop: Crop {
                left: 0.25,
                ..Crop::default()
            },
            ..image.into()
        }),
    );
    let mut table = Table::new(3, 3, 0, 0);
    let cells = [
        ["项目", "数量", "说明"],
        ["纸张", "200", "A4 复印纸"],
        ["笔", "50", "黑色签字笔"],
    ];
    for (r, row) in cells.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            table.rows[r].cells[c].text = TextBody::from_text(text);
        }
    }
    table.columns = vec![914_400, 914_400, 1_371_600];
    for row in &mut table.rows {
        row.height = 300_000;
    }
    let table = shape(9, inches(2.5, 4.8, 3.5, 1.2), ShapeKind::Table(table));
    let mut text_box = text_shape(10, inches(6.3, 4.8, 3.2, 1.0), "居中的文字框 centred");
    if let Some(text) = text_box.text_mut() {
        text.paragraphs[0].alignment = Some(Alignment::Center);
    }

    builder.push(Slide {
        notes: "Speaker notes that are not printed".into(),
        background: Some(Color::rgb(0xF4, 0xF4, 0xF4).into()),
        shapes: vec![
            title, body, ellipse, rounded, arrow, triangle, picture, table, text_box,
        ],
        ..Slide::new(SlideId(1), Layout::TitleAndContent)
    });
    builder.push(Slide {
        hidden: true,
        shapes: vec![text_shape(2, inches(1.0, 1.0, 4.0, 1.0), "Hidden slide")],
        ..Slide::new(SlideId(2), Layout::Blank)
    });
    let mut subtitle = text_shape(3, inches(1.5, 3.9, 7.0, 1.5), "第二张幻灯片的副标题");
    subtitle.placeholder = Some(Placeholder {
        kind: PlaceholderKind::Subtitle,
        index: 1,
    });
    let mut centre_title = text_shape(2, inches(1.0, 1.2, 8.0, 2.5), "Title slide");
    centre_title.placeholder = Some(Placeholder {
        kind: PlaceholderKind::CenterTitle,
        index: 0,
    });
    builder.push(Slide {
        shapes: vec![centre_title, subtitle],
        ..Slide::new(SlideId(3), Layout::Title)
    });
    builder.build()
}

#[test]
fn shapes_pictures_tables_and_text_are_drawn() {
    let (text_system, fonts) = text_system();
    let presentation = showcase();
    let pdf = export_presentation_pdf(&presentation, &fonts, &text_system).unwrap();
    assert_eq!(pdf.pages, 2);
    if let Some(path) = std::env::var_os("KERNOVA_SLIDES_PDF") {
        std::fs::write(path, &pdf.bytes).unwrap();
    }
    let text = pdf_text(&pdf.bytes);
    for words in [
        "季度报告：Kernova演示",
        "第一点：中文会在任意两个字之间折行，所以这一行很长也能放下",
        "SecondpointinEnglish,longenoughtowrap",
        "1.Numbered",
        "椭圆",
        "Turned",
        "项目",
        "A4复印纸",
        "黑色签字笔",
        "居中的文字框centred",
        "Titleslide",
        "第二张幻灯片的副标题",
    ] {
        assert!(text.contains(words), "{words:?} not in {text:?}");
    }
    assert!(!text.contains("Hiddenslide"));
    assert!(!text.contains("Speakernotes"));
    // The body's bullets are drawn as text.
    assert!(text.contains("•"), "{text:?}");
}

#[test]
fn a_presentation_with_no_slide_to_show_is_an_error() {
    let (text_system, fonts) = text_system();
    let mut builder = Presentation::builder();
    builder.push(Slide {
        hidden: true,
        ..Slide::new(SlideId(1), Layout::Blank)
    });
    let Err(error) = export_presentation_pdf(&builder.build(), &fonts, &text_system) else {
        panic!("a PDF of no pages");
    };
    assert!(error.to_string().contains("幻灯片"));
    assert!(export_presentation_pdf(&Presentation::new(), &fonts, &text_system).is_err());
}

#[test]
fn text_boxes_wrap_chinese_anywhere_and_latin_at_spaces() {
    let (text_system, fonts) = text_system();
    let style = BoxStyle {
        size: 10.0,
        ..BoxStyle::default()
    };
    let paragraph = |text: &str| BoxParagraph {
        runs: vec![BoxRun {
            text: text.into(),
            style: style.clone(),
        }],
        ..BoxParagraph::default()
    };
    let line_texts = |text: &str, width: f32, wrap: bool| -> Vec<String> {
        let laid = layout_text_box(&[paragraph(text)], width, wrap, &fonts, &text_system);
        laid.lines
            .iter()
            .map(|line| {
                line.fragments
                    .iter()
                    .map(|fragment| fragment.shaped.text.to_string())
                    .collect()
            })
            .collect()
    };
    // Ten Chinese characters in a box five and a half characters wide.
    let chinese = line_texts("中文排版测试看看好的", 55.0, true);
    assert_eq!(chinese.len(), 2, "{chinese:?}");
    assert_eq!(chinese.concat(), "中文排版测试看看好的");
    // Latin text breaks between words, never inside one.
    let latin = line_texts("several words that wrap", 60.0, true);
    assert!(latin.len() >= 2, "{latin:?}");
    assert!(
        latin.iter().all(|line| line
            .split(' ')
            .all(|word| "several words that wrap".contains(word))),
        "{latin:?}"
    );
    // Without wrapping, only line breaks end lines.
    assert_eq!(line_texts("several words that wrap", 60.0, false).len(), 1);
    assert_eq!(line_texts("two\nlines", 60.0, false).len(), 2);
    // Each line is below the last, and the box is as tall as its lines.
    let laid = layout_text_box(
        &[paragraph("中文排版测试看看好的")],
        55.0,
        true,
        &fonts,
        &text_system,
    );
    assert!(laid.lines[1].top >= laid.lines[0].top + laid.lines[0].height - 0.01);
    let last = laid.lines.last().unwrap();
    assert!((laid.height - (last.top + last.height)).abs() < 0.01);
}

#[test]
fn notes_pages_and_handouts_print_the_slides_chosen_hidden_ones_too() {
    use kernova_editor::slides_print::{A4, PrintLayout, PrintSettings};
    let (text_system, fonts) = text_system();
    let presentation = showcase();
    let every: Vec<usize> = (0..presentation.slides().len()).collect();
    let print = |layout: PrintLayout, landscape: bool| {
        let settings = PrintSettings {
            slides: every.clone(),
            layout,
            frame: true,
            paper: A4,
            landscape,
        };
        kernova_editor::slides_pdf::export_print_pdf(&presentation, &settings, &fonts, &text_system)
            .unwrap()
    };
    // Notes pages: one a slide, the hidden one too, on A4 upright, each
    // with its notes and its number.
    let notes = print(PrintLayout::Notes, false);
    assert_eq!(notes.pages, every.len());
    let imported = kernova_pdf::import(&notes.bytes).unwrap();
    let page = imported.document.page();
    assert!((page.width - A4.0).abs() < 1.0, "{}", page.width);
    assert!((page.height - A4.1).abs() < 1.0, "{}", page.height);
    let text = pdf_text(&notes.bytes);
    assert!(text.contains("Speakernotes"), "{text:?}");
    assert!(text.contains("Hiddenslide"), "{text:?}");
    // Handouts: all the slides on one page of six, across.
    let handouts = print(PrintLayout::Handouts(6), true);
    assert_eq!(handouts.pages, 1);
    let page = *kernova_pdf::import(&handouts.bytes)
        .unwrap()
        .document
        .page();
    assert!(page.width > page.height);
    let text = pdf_text(&handouts.bytes);
    assert!(text.contains("季度报告：Kernova演示"), "{text:?}");
    assert!(!text.contains("Speakernotes"));
    if let Some(path) = std::env::var_os("KERNOVA_SLIDES_NOTES_PDF") {
        std::fs::write(path, &notes.bytes).unwrap();
    }
}
