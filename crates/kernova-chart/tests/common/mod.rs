//! What the tests of charts share.

use kernova_chart::{Chart, ChartKind, Env, Phrases, Picture, PlainNumerals, Table};
use kernova_drawing::Palette;
use kernova_drawing::canvas::{Font, Fonts, TextSize};

/// Every letter half as wide as it is high, Chinese ones as wide.
struct Even;

impl Fonts for Even {
    fn measure(&self, text: &str, font: &Font) -> TextSize {
        let letter = |c: char| if c.is_ascii() { 0.5 } else { 1.0 };
        TextSize {
            width: text.chars().map(letter).sum::<f32>() * font.size,
            ascent: font.size * 0.9,
            descent: font.size * 0.3,
        }
    }
}

pub fn lay_out(chart: &Chart, width: f32, height: f32) -> Picture {
    let phrases = Phrases::chinese();
    let env = Env {
        fonts: &Even,
        numerals: &PlainNumerals,
        family: "Latin",
        east_asian: "Chinese",
        phrases: &phrases,
        palette: &Palette::default(),
    };
    chart.lay_out(width, height, &env)
}

/// A chart of a kind with the data Office puts in a new one.
pub fn new(kind: ChartKind) -> Chart {
    Chart::new(kind, &Table::sample(kind, &Phrases::chinese()), 9.0)
}
