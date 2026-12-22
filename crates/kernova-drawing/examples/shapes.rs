//! Draws a sheet of preset shapes as pictures, to look at them and to
//! compare them with what other programs draw.
//!
//! Reads lines of `page x y width height name adj=value…` from standard
//! input, in points, and writes `DIR/page-N.png`, two pixels to the point;
//! with `--text` or `--sites` for DIR, prints each shape's text area or
//! connection sites instead.

use kernova_drawing::geometry::Shade;
use kernova_drawing::presets::preset;
use kernova_drawing::{Path, Segment};
use std::io::BufRead;

const SCALE: f32 = 2.0;
const PAGE: (f32, f32) = (960.0, 720.0);

fn skia(path: &Path) -> Option<tiny_skia::Path> {
    let mut builder = tiny_skia::PathBuilder::new();
    for segment in &path.segments {
        match *segment {
            Segment::MoveTo(x, y) => builder.move_to(x, y),
            Segment::LineTo(x, y) => builder.line_to(x, y),
            Segment::CubicTo(a, b, c, d, x, y) => builder.cubic_to(a, b, c, d, x, y),
            Segment::Close => builder.close(),
        }
    }
    builder.finish()
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder to write to");
    let mut pages: Vec<tiny_skia::Pixmap> = Vec::new();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |i: usize| words[i].parse::<f32>().expect("a number");
        let page = number(0) as usize;
        let (x, y, w, h) = (number(1), number(2), number(3), number(4));
        let adjustments: Vec<(&str, i32)> = words[6..]
            .iter()
            .filter_map(|word| word.split_once('='))
            .map(|(name, value)| (name, value.parse().expect("a value")))
            .collect();
        let shape = preset(words[5]).unwrap_or_else(|| panic!("no shape {}", words[5]));
        let drawn = shape.draw(w, h, adjustments);
        if folder == "--sites" {
            let sites: Vec<String> = drawn
                .sites
                .iter()
                .map(|site| format!("{},{},{}", site.x, site.y, site.angle))
                .collect();
            println!("{}", sites.join(" "));
            continue;
        }
        if folder == "--text" {
            let text = drawn.text;
            println!("{} {} {} {}", text.x, text.y, text.right(), text.bottom());
            continue;
        }
        while pages.len() <= page {
            let mut pixmap =
                tiny_skia::Pixmap::new((PAGE.0 * SCALE) as u32, (PAGE.1 * SCALE) as u32).unwrap();
            pixmap.fill(tiny_skia::Color::WHITE);
            pages.push(pixmap);
        }
        let transform =
            tiny_skia::Transform::from_row(SCALE, 0.0, 0.0, SCALE, x * SCALE, y * SCALE);
        for part in drawn.paths {
            let Some(path) = skia(&part.path) else {
                continue;
            };
            let grey = match part.shade {
                Shade::None => None,
                Shade::Normal => Some(160),
                Shade::Lighten => Some(210),
                Shade::LightenLess => Some(185),
                Shade::Darken => Some(100),
                Shade::DarkenLess => Some(130),
                Shade::Percent(more) => Some((160 + i16::from(more)).clamp(0, 255) as u8),
            };
            let mut paint = tiny_skia::Paint {
                anti_alias: true,
                ..Default::default()
            };
            if let Some(grey) = grey {
                paint.set_color_rgba8(grey, grey, grey, 255);
                pages[page].fill_path(&path, &paint, tiny_skia::FillRule::EvenOdd, transform, None);
            }
            if part.outlined {
                paint.set_color_rgba8(0, 0, 0, 255);
                let stroke = tiny_skia::Stroke {
                    width: 1.25,
                    ..Default::default()
                };
                pages[page].stroke_path(&path, &paint, &stroke, transform, None);
            }
        }
    }
    for (i, page) in pages.iter().enumerate() {
        page.save_png(format!("{folder}/page-{i:02}.png")).unwrap();
    }
}
