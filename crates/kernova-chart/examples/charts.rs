//! Draws charts to look at: `charts DIR [light|dark] [NAME…]`, one sheet of
//! all kinds whose name holds one of the words, or each picture on its own
//! with `--each`.

use kernova_chart::{Chart, ChartKind, Env, Phrases, PlainNumerals, Table};
use kernova_drawing::canvas::Canvas;
use kernova_drawing::fonts::SystemFonts;
use kernova_drawing::raster::{RasterCanvas, png};
use kernova_drawing::*;

fn main() {
    let mut words = std::env::args().skip(1);
    let folder = words.next().expect("a folder to write to");
    let words: Vec<String> = words.collect();
    let dark = words.iter().any(|word| word == "dark");
    let wanted: Vec<&String> = words
        .iter()
        .filter(|word| !matches!(word.as_str(), "light" | "dark"))
        .collect();
    let kinds: Vec<ChartKind> = ChartKind::ALL
        .iter()
        .copied()
        .filter(|kind| {
            let name = format!("{kind:?}").to_lowercase();
            wanted.is_empty()
                || wanted
                    .iter()
                    .any(|word| name.contains(&word.to_lowercase()))
        })
        .collect();
    let fonts = SystemFonts;
    let phrases = Phrases::chinese();
    let palette = if dark {
        let night = ThemeColors {
            dark1: Color::rgb(0x26, 0x26, 0x26),
            light1: Color::rgb(0xF2, 0xF2, 0xF2),
            ..ThemeColors::default()
        };
        night.palette(true)
    } else {
        Palette::default()
    };
    let env = Env {
        fonts: &fonts,
        numerals: &PlainNumerals,
        family: "Inter",
        east_asian: "WenQuanYi Zen Hei",
        phrases: &phrases,
        palette: &palette,
    };
    let scene = Scene {
        palette: &palette,
        pictures: &NoPictures,
        kept: None,
    };
    let columns = 3.min(kinds.len().max(1));
    let (width, height) = (360.0, 216.0);
    let gap = 12.0;
    const DENSITY: f32 = 2.0;
    let across = columns as f32 * (width + gap) + gap;
    let down = kinds.len().div_ceil(columns) as f32 * (height + gap) + gap;
    let mut canvas = RasterCanvas::new(
        (across * DENSITY) as u32,
        (down * DENSITY) as u32,
        Affine::scale(DENSITY, DENSITY),
    )
    .unwrap()
    .with_glyphs(&fonts);
    canvas.clear(if dark {
        Rgba::rgb(0x14, 0x14, 0x14)
    } else {
        Rgba::rgb(0xF0, 0xF0, 0xF0)
    });
    for (i, kind) in kinds.iter().enumerate() {
        let table = Table::sample(*kind, &phrases);
        let chart = Chart::new(*kind, &table, 9.0);
        let picture = chart.lay_out(width, height, &env);
        let x = gap + (i % columns) as f32 * (width + gap);
        let y = gap + (i / columns) as f32 * (height + gap);
        canvas.push_transform(Affine::translate(x, y));
        picture.draw(&mut canvas, &scene);
        canvas.pop();
    }
    let look = if dark { "dark" } else { "light" };
    let name = wanted.first().map_or("all", |word| word.as_str());
    let picture = png(&canvas.finish().unwrap()).unwrap();
    std::fs::write(format!("{folder}/{name}-{look}.png"), picture).unwrap();
}
