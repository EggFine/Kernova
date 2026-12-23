//! Draws a presentation's slides into PNG files, as slide transitions do:
//! `slides <file.pptx> <directory> [width in pixels]`.

use gpui_kit::{WindowTextSystem, px, size};
use kernova_editor::drawing::page::SlideDrawing;
use kernova_editor::fonts::FontBook;
use kernova_editor::slide_view::{SlidePictures, slide_points};
use std::time::Instant;

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (Some(input), Some(output)) = (arguments.next(), arguments.next()) else {
        eprintln!("slides <file.pptx> <directory> [width in pixels]");
        std::process::exit(2);
    };
    let width: f32 = arguments
        .next()
        .and_then(|width| width.parse().ok())
        .unwrap_or(1920.0);
    let bytes = std::fs::read(input).expect("read the file");
    let presentation = kernova_pptx::import(&bytes)
        .expect("a presentation")
        .presentation;
    gpui_kit::application().run(move |cx| {
        let text_system = WindowTextSystem::new(cx.text_system().clone());
        let fonts = FontBook::new(text_system.all_font_names());
        let pictures = SlidePictures::new(presentation.images());
        let (wide, high) = slide_points(&presentation);
        let page = (size(px(width), px(width * high / wide)), 1.0);
        for index in 0..presentation.slides().len() {
            let begun = Instant::now();
            let Some(drawing) = SlideDrawing::new(
                &presentation,
                index,
                page,
                &fonts,
                &pictures,
                &text_system,
                cx.svg_renderer(),
            ) else {
                continue;
            };
            let taken_down = begun.elapsed();
            let begun = Instant::now();
            let Some(image) = drawing.draw() else {
                continue;
            };
            println!(
                "{}: laid out in {taken_down:.1?}, drawn in {:.1?}",
                index + 1,
                begun.elapsed()
            );
            let file = std::path::Path::new(&output).join(format!("{}.png", index + 1));
            std::fs::write(file, image.png().expect("a PNG file")).expect("write it");
        }
        std::process::exit(0);
    });
}
