//! Every preset shape with its name, light and dark: `gallery DIR`.

use kernova_drawing::canvas::{Canvas, Font, Fonts};
use kernova_drawing::fonts::SystemFonts;
use kernova_drawing::presets::preset;
use kernova_drawing::raster::{RasterCanvas, png};
use kernova_drawing::style::{LineEndKind, Outline, ShapeStyle};
use kernova_drawing::*;

const FILES: [&str; 9] = [
    include_str!("../src/presets/lines.geom"),
    include_str!("../src/presets/rectangles.geom"),
    include_str!("../src/presets/basic.geom"),
    include_str!("../src/presets/arrows.geom"),
    include_str!("../src/presets/math.geom"),
    include_str!("../src/presets/flowchart.geom"),
    include_str!("../src/presets/stars.geom"),
    include_str!("../src/presets/callouts.geom"),
    include_str!("../src/presets/buttons.geom"),
];

fn main() {
    let folder = std::env::args().nth(1).expect("a folder to write to");
    let fonts = SystemFonts::default();
    let names: Vec<&str> = FILES
        .iter()
        .flat_map(|file| file.lines())
        .filter_map(|line| line.strip_prefix("shape "))
        .flat_map(str::split_whitespace)
        .collect();
    const COLUMNS: usize = 17;
    const CELL: (f32, f32) = (76.0, 66.0);
    const DENSITY: f32 = 2.0;
    let rows = names.len().div_ceil(COLUMNS);
    for dark in [false, true] {
        let palette = if dark {
            Palette::default().on_dark()
        } else {
            Palette::default()
        };
        let scene = Scene {
            palette: &palette,
            pictures: &NoPictures,
            effects: None,
        };
        let mut canvas = RasterCanvas::new(
            (COLUMNS as f32 * CELL.0 * DENSITY) as u32,
            (rows as f32 * CELL.1 * DENSITY) as u32,
            Affine::scale(DENSITY, DENSITY),
        )
        .unwrap()
        .with_glyphs(&fonts);
        let (paper, ink) = if dark {
            (Rgba::rgb(0x20, 0x20, 0x20), Rgba::rgb(0xC8, 0xC8, 0xC8))
        } else {
            (Rgba::WHITE, Rgba::rgb(0x50, 0x50, 0x50))
        };
        canvas.clear(paper);
        for (i, name) in names.iter().enumerate() {
            let (x, y) = ((i % COLUMNS) as f32 * CELL.0, (i / COLUMNS) as f32 * CELL.1);
            let size = (52.0, 36.0);
            let drawn = preset(name).unwrap().draw(size.0, size.1, []);
            let accent = Color::theme(ThemeSlot::ACCENTS[0]);
            let connector = name.contains("onnector");
            let outline = Outline {
                tail: if connector {
                    LineEndKind::Triangle.into()
                } else {
                    Default::default()
                },
                ..Outline::new(accent.lum(0.75, 0.0), 9_525)
            };
            let style = ShapeStyle {
                fill: accent.lum(0.6, 0.4).into(),
                outline: Some(outline),
                ..ShapeStyle::default()
            };
            let place = Affine::translate(x + (CELL.0 - size.0) / 2.0, y + 8.0);
            draw_shape(&mut canvas, &drawn, size, place, &style, &scene);
            let mut font = Font {
                family: "Inter".into(),
                east_asian: "WenQuanYi Zen Hei".into(),
                size: 6.0,
                bold: false,
                italic: false,
            };
            let mut width = fonts.measure(name, &font).width;
            if width > CELL.0 - 4.0 {
                font.size *= (CELL.0 - 4.0) / width;
                width = CELL.0 - 4.0;
            }
            canvas.text(name, &font, ink, x + (CELL.0 - width) / 2.0, y + 56.0);
        }
        let look = if dark { "dark" } else { "light" };
        let picture = png(&canvas.finish().unwrap()).unwrap();
        std::fs::write(format!("{folder}/shapes-{look}.png"), picture).unwrap();
    }
}
