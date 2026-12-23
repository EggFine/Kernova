//! Cards: grey pictures that stand on a slide or in a text for what Kernova
//! cannot draw, such as a chart, so that it is seen, and can be moved,
//! copied and deleted like any picture. The file keeps the thing itself.
//!
//! In a text the marks of notes are cards as well: small ones, of nothing
//! but the number.

use flate2::Compression;
use flate2::write::ZlibEncoder;
use std::io::Write;

/// What a card stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Card {
    Chart,
    Diagram,
    Object,
    Ink,
    Picture,
    /// A shape or a group of them.
    Shape,
    TextBox,
    /// The mark of a footnote or an endnote.
    Note,
}

impl Card {
    /// What a picture says it is a card for, in its own data: that holds
    /// whatever size it was drawn for, and in Kernova's own files.
    pub fn of(picture: &[u8]) -> Option<Card> {
        // Behind the signature, the header and the palette.
        let start = 8 + (12 + 13) + (12 + PALETTE.as_flattened().len());
        let chunk = picture.get(start..)?;
        let length = u32::from_be_bytes(*chunk.first_chunk()?) as usize;
        let text = chunk.get(8..)?.get(..length)?;
        let name = text
            .strip_prefix(MARK)
            .filter(|_| &chunk[4..8] == b"tEXt")?;
        let name = name.split(|byte| *byte == b' ').next()?;
        CARDS
            .into_iter()
            .find(|card| card.name().as_bytes() == name)
    }

    /// What it stands for, in one word.
    pub fn name(self) -> &'static str {
        match self {
            Card::Chart => "chart",
            Card::Diagram => "diagram",
            Card::Object => "object",
            Card::Ink => "ink",
            Card::Picture => "picture",
            Card::Shape => "shape",
            Card::TextBox => "textbox",
            Card::Note => "note",
        }
    }
}

const CARDS: [Card; 8] = [
    Card::Chart,
    Card::Diagram,
    Card::Object,
    Card::Ink,
    Card::Picture,
    Card::Shape,
    Card::TextBox,
    Card::Note,
];

/// What stands before the name in the text a card has in its data.
const MARK: &[u8] = b"Comment\0Kernova card: ";

/// The colours of a card, by the numbers its pixels have.
const PALETTE: [[u8; 3]; 4] = [
    [0xF2, 0xF2, 0xF2],
    [0xBF, 0xBF, 0xBF],
    [0x8C, 0x8C, 0x8C],
    [0xFF, 0xFF, 0xFF],
];
const EDGE: u8 = 1;
const INK: u8 = 2;
const PAPER: u8 = 3;

/// The longest side of a card, in pixels.
const MAX_SIDE: f64 = 640.0;

/// The size in pixels of the card for a frame in EMU.
pub fn size(width: i64, height: i64) -> (u32, u32) {
    let (width, height) = if width <= 0 || height <= 0 {
        (320.0, 240.0)
    } else {
        (width as f64 / 9525.0, height as f64 / 9525.0)
    };
    let scale = (MAX_SIDE / width.max(height)).min(1.0);
    let side = |v: f64| (v * scale).round().max(8.0) as u32;
    (side(width), side(height))
}

/// Pixels being drawn on.
struct Canvas {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn fill(&mut self, x: i32, y: i32, width: i32, height: i32, color: u8) {
        for row in y.max(0)..(y + height).min(self.height) {
            let start = row * self.width;
            let (from, to) = (x.clamp(0, self.width), (x + width).clamp(0, self.width));
            self.pixels[(start + from) as usize..(start + to) as usize].fill(color);
        }
    }

    fn frame(&mut self, x: i32, y: i32, width: i32, height: i32, line: i32, color: u8) {
        self.fill(x, y, width, line, color);
        self.fill(x, y + height - line, width, line, color);
        self.fill(x, y, line, height, color);
        self.fill(x + width - line, y, line, height, color);
    }

    /// A line of squares from one point to another.
    fn stroke(&mut self, from: (f64, f64), to: (f64, f64), line: i32, color: u8) {
        let steps = (to.0 - from.0)
            .abs()
            .max((to.1 - from.1).abs())
            .ceil()
            .max(1.0);
        for step in 0..=steps as i32 {
            let t = f64::from(step) / steps;
            let x = from.0 + (to.0 - from.0) * t;
            let y = from.1 + (to.1 - from.1) * t;
            self.fill(x as i32 - line / 2, y as i32 - line / 2, line, line, color);
        }
    }
}

/// Draws a card and gives it as a PNG file. `which` is put into its data, to
/// tell it from others of the same size; it may be empty.
pub fn draw(card: Card, (width, height): (u32, u32), which: &str) -> Vec<u8> {
    let mut canvas = Canvas {
        width: width as i32,
        height: height as i32,
        pixels: vec![0; (width * height) as usize],
    };
    canvas.frame(0, 0, width as i32, height as i32, 1, EDGE);
    // The icon is drawn on a square of 24 by 24 units in the middle.
    let side = (f64::from(width.min(height)) * 0.4).clamp(8.0, 96.0);
    let unit = side / 24.0;
    let (left, top) = (
        (f64::from(width) - side) / 2.0,
        (f64::from(height) - side) / 2.0,
    );
    let x = |v: f64| (left + v * unit).round() as i32;
    let y = |v: f64| (top + v * unit).round() as i32;
    let line = (2.0 * unit).round().max(1.0) as i32;
    let mut block = |x0: f64, y0: f64, x1: f64, y1: f64, color: u8| {
        let (left, top) = (x(x0), y(y0));
        canvas.fill(
            left,
            top,
            (x(x1) - left).max(1),
            (y(y1) - top).max(1),
            color,
        );
    };
    match card {
        Card::Chart => {
            block(3.0, 12.0, 8.0, 21.0, INK);
            block(10.0, 4.0, 15.0, 21.0, INK);
            block(17.0, 8.0, 22.0, 21.0, INK);
            block(1.0, 21.0, 24.0, 23.0, INK);
        }
        Card::Diagram => {
            block(8.0, 2.0, 16.0, 8.0, INK);
            block(1.0, 16.0, 9.0, 22.0, INK);
            block(15.0, 16.0, 23.0, 22.0, INK);
            block(11.0, 8.0, 13.0, 12.0, INK);
            block(4.0, 11.0, 20.0, 13.0, INK);
            block(4.0, 12.0, 6.0, 16.0, INK);
            block(18.0, 12.0, 20.0, 16.0, INK);
        }
        Card::Object => {
            block(2.0, 3.0, 22.0, 21.0, INK);
            for row in 0..3 {
                for column in 0..3 {
                    let (x, y) = (3.5 + 6.0 * f64::from(column), 4.5 + 5.33 * f64::from(row));
                    block(x, y, x + 5.0, y + 4.33, PAPER);
                }
            }
        }
        Card::Ink => {
            let points = [
                (2.0, 15.0),
                (7.0, 6.0),
                (10.0, 17.0),
                (15.0, 7.0),
                (17.0, 16.0),
                (22.0, 11.0),
            ];
            for pair in points.windows(2) {
                let at = |p: (f64, f64)| (left + p.0 * unit, top + p.1 * unit);
                canvas.stroke(at(pair[0]), at(pair[1]), line, INK);
            }
        }
        Card::Picture => {
            canvas.frame(
                x(1.0),
                y(3.0),
                x(23.0) - x(1.0),
                y(21.0) - y(3.0),
                line,
                INK,
            );
            let at = |p: (f64, f64)| (left + p.0 * unit, top + p.1 * unit);
            for pair in [
                (4.0, 18.0),
                (10.0, 10.0),
                (14.0, 15.0),
                (16.0, 13.0),
                (20.0, 18.0),
            ]
            .windows(2)
            {
                canvas.stroke(at(pair[0]), at(pair[1]), line, INK);
            }
            canvas.fill(x(16.0), y(6.0), x(19.0) - x(16.0), y(9.0) - y(6.0), INK);
        }
        Card::Shape => {
            block(1.0, 3.0, 15.0, 15.0, INK);
            block(8.0, 9.0, 23.0, 22.0, EDGE);
            block(8.0, 9.0, 15.0, 15.0, PAPER);
        }
        Card::TextBox => {
            canvas.frame(
                x(1.0),
                y(3.0),
                x(23.0) - x(1.0),
                y(21.0) - y(3.0),
                line,
                INK,
            );
            let mut block = |x0: f64, y0: f64, x1: f64, y1: f64| {
                let (left, top) = (x(x0), y(y0));
                canvas.fill(left, top, (x(x1) - left).max(1), (y(y1) - top).max(1), INK);
            };
            block(7.0, 7.0, 17.0, 9.5);
            block(10.75, 7.0, 13.25, 17.5);
        }
        Card::Note => {}
    }
    png(width, height, &canvas.pixels, &PALETTE, &[], card, which)
}

/// How many pixels high a note's mark is drawn, for a line of text.
const MARK_HEIGHT: i32 = 96;
/// The colours of a note's mark, all of them black: more and more of it.
const SHADES: [u8; 4] = [0, 0x55, 0xAA, 0xFF];

/// The strokes of a letter of a note's mark in a box one unit high, and how
/// wide the box is.
fn strokes(letter: char) -> (&'static [&'static [(f64, f64)]], f64) {
    match letter {
        '0' => (
            &[&[
                (0.28, 0.0),
                (0.1, 0.12),
                (0.02, 0.35),
                (0.02, 0.65),
                (0.1, 0.88),
                (0.28, 1.0),
                (0.46, 0.88),
                (0.54, 0.65),
                (0.54, 0.35),
                (0.46, 0.12),
                (0.28, 0.0),
            ]],
            0.56,
        ),
        '1' => (&[&[(0.1, 0.18), (0.32, 0.0), (0.32, 1.0)]], 0.56),
        '2' => (
            &[&[
                (0.04, 0.22),
                (0.12, 0.05),
                (0.3, 0.0),
                (0.47, 0.08),
                (0.52, 0.27),
                (0.44, 0.47),
                (0.03, 1.0),
                (0.54, 1.0),
            ]],
            0.56,
        ),
        '3' => (
            &[&[
                (0.05, 0.12),
                (0.27, 0.0),
                (0.47, 0.08),
                (0.5, 0.28),
                (0.4, 0.43),
                (0.22, 0.47),
                (0.42, 0.52),
                (0.54, 0.7),
                (0.48, 0.92),
                (0.27, 1.0),
                (0.03, 0.9),
            ]],
            0.56,
        ),
        '4' => (
            &[&[(0.42, 1.0), (0.42, 0.0), (0.02, 0.7), (0.56, 0.7)]],
            0.58,
        ),
        '5' => (
            &[&[
                (0.48, 0.0),
                (0.1, 0.0),
                (0.06, 0.45),
                (0.28, 0.37),
                (0.48, 0.46),
                (0.54, 0.67),
                (0.46, 0.91),
                (0.26, 1.0),
                (0.03, 0.9),
            ]],
            0.56,
        ),
        '6' => (
            &[&[
                (0.46, 0.05),
                (0.27, 0.02),
                (0.1, 0.2),
                (0.02, 0.55),
                (0.06, 0.85),
                (0.27, 1.0),
                (0.48, 0.9),
                (0.54, 0.68),
                (0.46, 0.46),
                (0.27, 0.4),
                (0.06, 0.55),
            ]],
            0.56,
        ),
        '7' => (&[&[(0.02, 0.0), (0.54, 0.0), (0.2, 1.0)]], 0.56),
        '8' => (
            &[
                &[
                    (0.28, 0.0),
                    (0.1, 0.07),
                    (0.06, 0.24),
                    (0.14, 0.4),
                    (0.28, 0.46),
                    (0.42, 0.4),
                    (0.5, 0.24),
                    (0.46, 0.07),
                    (0.28, 0.0),
                ],
                &[
                    (0.28, 0.46),
                    (0.08, 0.55),
                    (0.02, 0.74),
                    (0.09, 0.93),
                    (0.28, 1.0),
                    (0.47, 0.93),
                    (0.54, 0.74),
                    (0.48, 0.55),
                    (0.28, 0.46),
                ],
            ],
            0.56,
        ),
        '9' => (
            &[&[
                (0.1, 0.95),
                (0.29, 0.98),
                (0.46, 0.8),
                (0.54, 0.45),
                (0.5, 0.15),
                (0.29, 0.0),
                (0.08, 0.1),
                (0.02, 0.32),
                (0.1, 0.54),
                (0.29, 0.6),
                (0.5, 0.45),
            ]],
            0.56,
        ),
        'i' => (
            &[&[(0.1, 0.35), (0.1, 1.0)], &[(0.1, 0.1), (0.1, 0.12)]],
            0.2,
        ),
        'l' => (&[&[(0.1, 0.0), (0.1, 1.0)]], 0.2),
        'v' => (&[&[(0.02, 0.35), (0.24, 1.0), (0.46, 0.35)]], 0.48),
        'x' => (
            &[&[(0.02, 0.35), (0.44, 1.0)], &[(0.44, 0.35), (0.02, 1.0)]],
            0.46,
        ),
        'c' => (
            &[&[
                (0.44, 0.45),
                (0.25, 0.35),
                (0.07, 0.47),
                (0.02, 0.68),
                (0.08, 0.9),
                (0.25, 1.0),
                (0.44, 0.9),
            ]],
            0.46,
        ),
        // An asterisk, for a mark of the writer's own.
        _ => (
            &[
                &[(0.25, 0.1), (0.25, 0.6)],
                &[(0.03, 0.22), (0.47, 0.48)],
                &[(0.47, 0.22), (0.03, 0.48)],
            ],
            0.5,
        ),
    }
}

/// Draws the mark of a note, a small raised number, and gives it as a PNG
/// file. It is meant to be shown as high as a line of the text is large.
pub fn draw_note(label: &str, which: &str) -> Vec<u8> {
    // The number takes the upper part, and room around it.
    let unit = f64::from(MARK_HEIGHT) * 0.5;
    let top = f64::from(MARK_HEIGHT) * 0.1;
    let (gap, thick) = (unit * 0.16, unit * 0.065);
    let mut lines: Vec<((f64, f64), (f64, f64))> = Vec::new();
    let mut left = gap;
    for letter in label.chars() {
        let (strokes, width) = strokes(letter);
        for stroke in strokes {
            let at = |(x, y): (f64, f64)| (left + x * unit, top + y * unit);
            lines.extend(stroke.windows(2).map(|pair| (at(pair[0]), at(pair[1]))));
        }
        left += width * unit + gap;
    }
    let (width, height) = (left.ceil().max(8.0) as i32, MARK_HEIGHT);
    let mut pixels = vec![0u8; (width * height) as usize];
    for (from, to) in lines {
        let reach = thick + 1.0;
        let columns = (from.0.min(to.0) - reach) as i32..=(from.0.max(to.0) + reach) as i32;
        let rows = (from.1.min(to.1) - reach) as i32..=(from.1.max(to.1) + reach) as i32;
        for y in rows.filter(|y| (0..height).contains(y)) {
            for x in columns.clone().filter(|x| (0..width).contains(x)) {
                let (px, py) = (f64::from(x) + 0.5 - from.0, f64::from(y) + 0.5 - from.1);
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let along = (px * dx + py * dy) / (dx * dx + dy * dy).max(1e-9);
                let along = along.clamp(0.0, 1.0);
                let away = (px - along * dx).hypot(py - along * dy);
                let shade = ((thick + 0.5 - away).clamp(0.0, 1.0) * 3.0).round() as u8;
                let pixel = &mut pixels[(y * width + x) as usize];
                *pixel = (*pixel).max(shade);
            }
        }
    }
    let size = (width as u32, height as u32);
    png(
        size.0,
        size.1,
        &pixels,
        &[[0; 3]; 4],
        &SHADES,
        Card::Note,
        which,
    )
}

/// A PNG file of pixels numbered by a palette, two bits each; `shades` say
/// how much there is of each of its colours, all of it where they do not.
fn png(
    width: u32,
    height: u32,
    pixels: &[u8],
    palette: &[[u8; 3]; 4],
    shades: &[u8],
    card: Card,
    which: &str,
) -> Vec<u8> {
    let mut rows = Vec::with_capacity((width as usize / 4 + 2) * height as usize);
    for row in pixels.chunks(width as usize) {
        rows.push(0);
        for four in row.chunks(4) {
            let byte = (0..4).fold(0, |byte, n| (byte << 2) | four.get(n).copied().unwrap_or(0));
            rows.push(byte);
        }
    }
    let mut packer = ZlibEncoder::new(Vec::new(), Compression::default());
    // Writing to memory cannot fail.
    let _ = packer.write_all(&rows);
    let packed = packer.finish().unwrap_or_default();

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let mut check = flate2::Crc::new();
        check.update(name);
        check.update(data);
        out.extend(name);
        out.extend(data);
        out.extend(check.sum().to_be_bytes());
    };
    let mut header = Vec::new();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    // Two bits a pixel, numbers of a palette, and nothing unusual.
    header.extend([2, 3, 0, 0, 0]);
    chunk(b"IHDR", &header);
    chunk(b"PLTE", palette.as_flattened());
    let space = if which.is_empty() { "" } else { " " };
    let which = [space.as_bytes(), which.as_bytes()].concat();
    chunk(b"tEXt", &[MARK, card.name().as_bytes(), &which].concat());
    if !shades.is_empty() {
        chunk(b"tRNS", shades);
    }
    chunk(b"IDAT", &packed);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(png: &[u8], at: usize) -> u32 {
        u32::from_be_bytes(*png[at..].first_chunk().unwrap())
    }

    #[test]
    fn cards_are_pictures_of_their_frame() {
        assert_eq!(size(9525 * 400, 9525 * 200), (400, 200));
        assert_eq!(size(9525 * 6400, 9525 * 640), (640, 64));
        assert_eq!(size(0, 0), (320, 240));
        for card in CARDS {
            for wanted in [(400, 300), (640, 8), (8, 8), (9, 333)] {
                for which in ["", "17"] {
                    let bytes = draw(card, wanted, which);
                    assert_eq!((side(&bytes, 16), side(&bytes, 20)), wanted);
                    assert!(bytes.len() < 2500, "{}", bytes.len());
                    assert_eq!(Card::of(&bytes), Some(card));
                    assert_eq!(Card::of(&bytes[..80]), None);
                }
            }
        }
    }

    #[test]
    fn the_mark_of_a_note_is_as_wide_as_its_number() {
        let (one, many) = (draw_note("1", "a"), draw_note("1024", "a"));
        assert_eq!(Card::of(&one), Some(Card::Note));
        assert!(side(&many, 16) > 3 * side(&one, 16));
        assert_eq!(side(&one, 20), side(&many, 20));
        assert_ne!(one, draw_note("1", "b"));
        assert!(many.len() < 2500, "{}", many.len());
    }
}
