//! The dots of DrawingML's preset patterns.

use crate::canvas::Bitmap;
use crate::color::Rgba;
use crate::style::Pattern;

/// How large a dot of a pattern is, in points: a pixel at 96 to the inch.
pub const DOT: f32 = 0.75;

impl Pattern {
    /// Whether the dot at `(x, y)` is ink; the pattern repeats every eight.
    pub fn inked(self, x: u32, y: u32) -> bool {
        let (x, y) = (x % 8, y % 8);
        // Along the two diagonals.
        let down = (x + 8 - y) % 8;
        let up = (x + y) % 8;
        // Pictures drawn dot by dot, a row to a byte, the left dot highest.
        let drawn = |rows: [u8; 8]| rows[y as usize] >> (7 - x) & 1 == 1;
        match self {
            Pattern::Percent5 => (x, y) == (0, 0) || (x, y) == (4, 4),
            Pattern::Percent10 => y % 4 == 0 && x % 4 == (y / 4) * 2,
            Pattern::Percent20 => y % 2 == 0 && x % 4 == y % 4,
            Pattern::Percent25 => x % 4 == (y % 2) * 2,
            Pattern::Percent30 => (x + y) % 2 == 0 && (y % 2 == 0 || x % 4 == y % 4),
            Pattern::Percent40 => (x + y) % 2 == 0 && !(y % 4 == 3 && x == y),
            Pattern::Percent50 => (x + y) % 2 == 0,
            Pattern::Percent60 => (x + y) % 2 == 0 || (y % 2 == 0 && x % 4 == (y + 1) % 4),
            Pattern::Percent70 => x % 4 != (y % 2) * 2,
            Pattern::Percent75 => !(y % 2 == 0 && x % 4 == y % 4),
            Pattern::Percent80 => !(y % 4 == 0 && x % 4 == (y / 4) * 2),
            Pattern::Percent90 => (x, y) != (0, 0) && (x, y) != (4, 4),
            Pattern::Horizontal => y == 0,
            Pattern::Vertical => x == 0,
            Pattern::LightHorizontal => y % 4 == 0,
            Pattern::LightVertical => x % 4 == 0,
            Pattern::DarkHorizontal => y % 4 < 2,
            Pattern::DarkVertical => x % 4 < 2,
            Pattern::NarrowHorizontal => y % 2 == 0,
            Pattern::NarrowVertical => x % 2 == 0,
            Pattern::DashedHorizontal => (y == 0 && x < 4) || (y == 4 && x >= 4),
            Pattern::DashedVertical => (x == 0 && y < 4) || (x == 4 && y >= 4),
            Pattern::Cross => x == 0 || y == 0,
            Pattern::DownDiagonal => down == 0,
            Pattern::UpDiagonal => up == 7,
            Pattern::LightDownDiagonal => down % 4 == 0,
            Pattern::LightUpDiagonal => up % 4 == 3,
            Pattern::DarkDownDiagonal => down % 4 < 2,
            Pattern::DarkUpDiagonal => up % 4 > 1,
            Pattern::WideDownDiagonal => down < 3,
            Pattern::WideUpDiagonal => up > 4,
            Pattern::DashedDownDiagonal => down % 4 == 0 && (2..6).contains(&y),
            Pattern::DashedUpDiagonal => up % 4 == 3 && (2..6).contains(&y),
            Pattern::DiagonalCross => down == 0 || up == 7,
            Pattern::SmallCheck => (x / 2 + y / 2) % 2 == 0,
            Pattern::LargeCheck => (x / 4 + y / 4) % 2 == 0,
            Pattern::SmallGrid => x % 4 == 0 || y % 4 == 0,
            Pattern::LargeGrid => x == 0 || y == 0,
            Pattern::DottedGrid => (y == 0 && x % 2 == 0) || (x == 0 && y % 2 == 0),
            Pattern::SmallConfetti => drawn([0x80, 0x08, 0x40, 0x02, 0x10, 0x01, 0x20, 0x04]),
            Pattern::LargeConfetti => drawn([0xB1, 0x30, 0x03, 0x1B, 0xD8, 0xC0, 0x0C, 0x8D]),
            Pattern::HorizontalBrick => drawn([0xFF, 0x80, 0x80, 0x80, 0xFF, 0x08, 0x08, 0x08]),
            Pattern::DiagonalBrick => drawn([0x01, 0x02, 0x04, 0x08, 0x18, 0x24, 0x42, 0x81]),
            Pattern::SolidDiamond => drawn([0x10, 0x38, 0x7C, 0xFE, 0x7C, 0x38, 0x10, 0x00]),
            Pattern::OutlinedDiamond => drawn([0x82, 0x44, 0x28, 0x10, 0x28, 0x44, 0x82, 0x01]),
            Pattern::DottedDiamond => drawn([0x80, 0x00, 0x22, 0x00, 0x08, 0x00, 0x22, 0x00]),
            Pattern::Plaid => drawn([0xAA, 0x55, 0xAA, 0x55, 0xF0, 0xF0, 0xF0, 0xF0]),
            Pattern::Sphere => drawn([0x77, 0x98, 0xF8, 0xF8, 0x77, 0x89, 0x8F, 0x8F]),
            Pattern::Weave => drawn([0x88, 0x54, 0x22, 0x45, 0x88, 0x14, 0x22, 0x51]),
            Pattern::Divot => drawn([0x00, 0x10, 0x08, 0x10, 0x00, 0x01, 0x80, 0x01]),
            Pattern::Shingle => drawn([0x03, 0x84, 0x48, 0x30, 0x0C, 0x02, 0x01, 0x01]),
            Pattern::Wave => drawn([0x00, 0x18, 0x25, 0xC0, 0x00, 0x18, 0x25, 0xC0]),
            Pattern::Trellis => drawn([0xFF, 0x66, 0xFF, 0x99, 0xFF, 0x66, 0xFF, 0x99]),
            Pattern::ZigZag => drawn([0x81, 0x42, 0x24, 0x18, 0x81, 0x42, 0x24, 0x18]),
        }
    }

    /// Eight dots square in two colours, to lay side by side.
    pub fn tile(self, ink: Rgba, paper: Rgba) -> Option<Bitmap> {
        let mut dots = Vec::with_capacity(8 * 8 * 4);
        for y in 0..8 {
            for x in 0..8 {
                let color = if self.inked(x, y) { ink } else { paper };
                dots.extend_from_slice(&[color.r, color.g, color.b, color.a]);
            }
        }
        Bitmap::from_straight(8, 8, dots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_percent_patterns_get_darker() {
        let inked = |pattern: Pattern| {
            (0..64)
                .filter(|dot| pattern.inked(dot % 8, dot / 8))
                .count()
        };
        let percents = [
            Pattern::Percent5,
            Pattern::Percent10,
            Pattern::Percent20,
            Pattern::Percent25,
            Pattern::Percent30,
            Pattern::Percent40,
            Pattern::Percent50,
            Pattern::Percent60,
            Pattern::Percent70,
            Pattern::Percent75,
            Pattern::Percent80,
            Pattern::Percent90,
        ]
        .map(inked);
        assert!(
            percents.is_sorted() && percents[0] < percents[11],
            "{percents:?}"
        );
        for pattern in Pattern::ALL {
            let count = inked(*pattern);
            assert!(count > 0 && count < 64, "{}", pattern.name());
        }
        assert_eq!(Pattern::ALL.len(), 54);
    }
}
