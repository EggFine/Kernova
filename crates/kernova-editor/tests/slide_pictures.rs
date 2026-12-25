//! Whole slides drawn into pictures, as slide transitions use them, with the
//! platform's real text system.

use gpui_kit::{SvgRenderer, TextSystem, WindowTextSystem, px, size};
use kernova_drawing::Bitmap;
use kernova_editor::drawing::page::{SlideDrawing, SlideImage};
use kernova_editor::fonts::FontBook;
use kernova_editor::slide_view::SlidePictures;
use kernova_slides::{
    Color, Effects, Fill, Form, Frame, Geometry, Gradient, ImageData, Layout, Origin, Outline,
    Pattern, PatternFill, Picture, PictureColors, PictureLook, Presentation, Recolor, RunFormat,
    Shadow, Shape, ShapeId, ShapeKind, TextBody, TextParagraph, TextRun, picture_fill,
};
use std::sync::Arc;

const EMU: i64 = 12_700;

fn dot(bitmap: &Bitmap, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * bitmap.width() + x) * 4) as usize;
    bitmap.dots()[at..at + 4].try_into().unwrap()
}

/// A picture file of two halves, red on the left and blue on the right.
fn halves() -> Vec<u8> {
    let dots = (0..32).flat_map(|at| match at % 8 {
        0..4 => [200, 0, 0, 255],
        _ => [0, 0, 200, 255],
    });
    let bitmap = Bitmap::new(8, 4, dots.collect()).unwrap();
    kernova_drawing::raster::png(&bitmap).unwrap()
}

/// The first slide drawn on another thread, a dot to each point.
fn drawn(presentation: &Presentation) -> SlideImage {
    let text_system = WindowTextSystem::new(Arc::new(TextSystem::new(
        gpui_kit::platform::current_text_system(),
    )));
    let fonts = FontBook::new(text_system.all_font_names());
    let pictures = SlidePictures::new(presentation.images());
    let (width, height) = kernova_editor::slide_view::slide_points(presentation);
    // Half a pixel to a point, and two dots to a pixel.
    let page = (size(px(width / 2.0), px(height / 2.0)), 2.0);
    let svg = SvgRenderer::new(Arc::new(()));
    let drawing =
        SlideDrawing::new(presentation, 0, page, &fonts, &pictures, &text_system, svg).unwrap();
    std::thread::spawn(move || drawing.draw())
        .join()
        .unwrap()
        .unwrap()
}

#[test]
fn a_slide_is_drawn_whole_on_another_thread() {
    let mut presentation = Presentation::new();
    let shape = |frame, kind| Shape::new(ShapeId(0), "Shape", frame, kind);
    presentation
        .edit(Origin::User, |tx| {
            let image = tx.add_image(ImageData::from_bytes(halves()).unwrap())?;
            let slide = tx.add_slide(0, Layout::Blank)?;
            let green = Color::rgb(10, 60, 30).into();
            tx.set_background(slide, Some(green))?;
            let filled = Geometry {
                preset: "ellipse".into(),
                fill: Color::rgb(250, 240, 20).into(),
                text: TextBody {
                    paragraphs: vec![TextParagraph {
                        runs: vec![TextRun {
                            format: RunFormat {
                                size: Some(40.0),
                                color: Some(Color::BLACK),
                                ..RunFormat::default()
                            },
                            ..TextRun::new("HHHH")
                        }],
                        ..TextParagraph::default()
                    }],
                    ..TextBody::default()
                },
                ..Geometry::default()
            };
            let frame = Frame::new(100 * EMU, 100 * EMU, 200 * EMU, 100 * EMU);
            tx.add_shape(slide, shape(frame, ShapeKind::Geometry(filled)))?;
            // Upside down, so blue is on the left.
            let frame = Frame {
                rotation: 180.0,
                ..Frame::new(400 * EMU, 100 * EMU, 80 * EMU, 40 * EMU)
            };
            let picture = Picture::from(image);
            tx.add_shape(slide, shape(frame, ShapeKind::Picture(picture)))?;
            Ok(())
        })
        .unwrap();
    let (width, height) = kernova_editor::slide_view::slide_points(&presentation);
    let image = drawn(&presentation);
    let bitmap = &image.bitmap;
    assert_eq!(
        (bitmap.width(), bitmap.height()),
        (width as u32, height as u32)
    );
    assert_eq!(dot(bitmap, 5, 5), [10, 60, 30, 255]);
    assert_eq!(dot(bitmap, 200, 185), [250, 240, 20, 255]);
    let [r, _, b, _] = dot(bitmap, 410, 120);
    assert!(b > 150 && r < 50, "blue on the left");
    let [r, _, b, _] = dot(bitmap, 470, 120);
    assert!(r > 150 && b < 50, "red on the right");
    // Letters, inside the ellipse and nowhere else.
    let dark = |x: u32, y: u32| dot(bitmap, x, y)[0] < 40 && dot(bitmap, x, y)[1] < 40;
    let letters = (100..300).any(|x| (100..200).any(|y| dark(x, y)));
    assert!(letters, "the text shows");
    // The window takes the same picture, blue first.
    let bytes = image.image.as_bytes(0).unwrap();
    assert_eq!(bytes[..4], [30, 60, 10, 255]);
    assert!(image.png().unwrap().starts_with(b"\x89PNG"));
}

#[test]
fn a_dressed_picture_shows_its_line_its_form_and_its_colours() {
    let mut presentation = Presentation::new();
    let green = Color::rgb(0, 160, 0);
    let dressed = |image, turned: f64, y: i64| {
        let picture = Picture {
            look: PictureLook {
                form: Form::preset("ellipse"),
                outline: Some(Outline::new(green, 10 * EMU)),
                colors: PictureColors {
                    recolor: Some(Recolor::Duotone {
                        dark: Color::BLACK,
                        light: Color::BLACK,
                    }),
                    ..PictureColors::default()
                },
                ..PictureLook::default()
            },
            ..Picture::from(image)
        };
        let mut frame = Frame::new(100 * EMU, y * EMU, 200 * EMU, 100 * EMU);
        frame.rotation = turned;
        Shape::new(ShapeId(0), "Picture", frame, ShapeKind::Picture(picture))
    };
    presentation
        .edit(Origin::User, |tx| {
            let image = tx.add_image(ImageData::from_bytes(halves()).unwrap())?;
            let slide = tx.add_slide(0, Layout::Blank)?;
            tx.add_shape(slide, dressed(image, 0.0, 50))?;
            tx.add_shape(slide, dressed(image, 180.0, 250))
        })
        .unwrap();
    let image = drawn(&presentation);
    let at = |x, y| dot(&image.bitmap, x, y);
    for y in [50, 250] {
        // Its corner is cut off, its colours are changed, and its line goes
        // around it.
        assert_eq!(at(104, y + 4), [255, 255, 255, 255]);
        assert_eq!(at(200, y + 50), [0, 0, 0, 255]);
        assert_eq!(at(200, y + 4), [0, 0, 0, 255]);
        assert_eq!(at(200, y - 5), [0, 160, 0, 255]);
        assert_eq!(at(95, y + 50), [0, 160, 0, 255]);
        assert_eq!(at(200, y - 13), [255, 255, 255, 255]);
    }
}

#[test]
fn shapes_and_cells_show_whatever_fills_them() {
    let red = Color::rgb(200, 0, 0);
    let mut presentation = Presentation::new();
    presentation
        .edit(Origin::User, |tx| {
            let image = tx.add_image(ImageData::from_bytes(halves()).unwrap())?;
            let slide = tx.add_slide(0, Layout::Blank)?;
            tx.set_background(slide, Some(picture_fill(image).into()))?;
            let fills: [Fill; 3] = [
                Gradient::linear(Color::BLACK, Color::WHITE, 0.0).into(),
                PatternFill {
                    pattern: Pattern::Horizontal,
                    ink: red,
                    paper: Color::WHITE,
                }
                .into(),
                picture_fill(image).into(),
            ];
            for (column, fill) in (0..).zip(&fills) {
                let frame = Frame::new((100 + 200 * column) * EMU, 100 * EMU, 100 * EMU, 80 * EMU);
                let shape = tx.add_geometry(slide, "rect", frame)?;
                tx.set_fill(shape, fill.clone())?;
                tx.set_outline(shape, None)?;
                if column == 0 {
                    let effects = Effects {
                        shadow: Some(Shadow {
                            color: Color::rgb(0, 200, 0),
                            blur: 0,
                            distance: 20 * EMU,
                            direction: 90.0,
                            ..Shadow::default()
                        }),
                        ..Effects::default()
                    };
                    tx.set_effects(shape, effects)?;
                }
            }
            let frame = Frame::new(100 * EMU, 300 * EMU, 300 * EMU, 80 * EMU);
            let table = tx.add_table(slide, 1, 3, frame)?;
            tx.update_shape(table, |shape| {
                if let ShapeKind::Table(table) = &mut shape.kind {
                    table.style = None;
                    for (cell, fill) in table.rows[0].cells.iter_mut().zip(&fills) {
                        cell.fill = Some(fill.clone());
                    }
                }
            })
        })
        .unwrap();
    let image = drawn(&presentation);
    let bitmap = &image.bitmap;
    let blue_right = |x: u32, y: u32| {
        let ([r, ..], [_, _, b, _]) = (dot(bitmap, x, y), dot(bitmap, x + 70, y));
        assert!(r > 150 && b > 150, "the picture at {x}, {y}");
    };
    // The slide's background, a shape's fill and a cell's.
    let [r, _, b, _] = dot(bitmap, 20, 20);
    assert!(r > 150 && b < 50);
    let [r, _, b, _] = dot(bitmap, 940, 20);
    assert!(b > 150 && r < 50);
    blue_right(515, 140);
    blue_right(315, 340);
    // From black on the left to white on the right.
    for y in [140, 340] {
        let (left, middle, right) = (
            dot(bitmap, 105, y)[0],
            dot(bitmap, 150, y)[0],
            dot(bitmap, 195, y)[0],
        );
        assert!(left < 30 && (90..170).contains(&middle) && right > 225);
    }
    // One line in eight.
    let inked = (100..180).filter(|y| dot(bitmap, 350, *y) == [200, 0, 0, 255]);
    assert_eq!(inked.count(), 10);
    // The shadow, straight below.
    assert_eq!(dot(bitmap, 150, 190), [0, 200, 0, 255]);
}
