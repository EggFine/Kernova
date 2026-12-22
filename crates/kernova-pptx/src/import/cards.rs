//! Cards: grey pictures that stand on a slide for what Kernova cannot draw,
//! such as a chart, so that it is seen, and can be moved, copied and
//! deleted like any shape. The file keeps the thing itself.

use flate2::Compression;
use flate2::write::ZlibEncoder;
use std::io::Write;

/// What a card stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Card {
    Chart,
    Diagram,
    Object,
    Ink,
    Picture,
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
        CARDS
            .into_iter()
            .find(|card| card.name().as_bytes() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Card::Chart => "chart",
            Card::Diagram => "diagram",
            Card::Object => "object",
            Card::Ink => "ink",
            Card::Picture => "picture",
        }
    }
}

const CARDS: [Card; 5] = [
    Card::Chart,
    Card::Diagram,
    Card::Object,
    Card::Ink,
    Card::Picture,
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
pub(crate) fn size(width: i64, height: i64) -> (u32, u32) {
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

/// Draws a card and gives it as a PNG file.
pub(crate) fn draw(card: Card, (width, height): (u32, u32)) -> Vec<u8> {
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
    }
    png(width, height, &canvas.pixels, card)
}

/// A PNG file of pixels numbered by [`PALETTE`], two bits each.
fn png(width: u32, height: u32, pixels: &[u8], card: Card) -> Vec<u8> {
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
    chunk(b"PLTE", PALETTE.as_flattened());
    chunk(b"tEXt", &[MARK, card.name().as_bytes()].concat());
    chunk(b"IDAT", &packed);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_slides::ImageData;

    #[test]
    fn cards_are_pictures_of_their_frame() {
        assert_eq!(size(9525 * 400, 9525 * 200), (400, 200));
        assert_eq!(size(9525 * 6400, 9525 * 640), (640, 64));
        assert_eq!(size(0, 0), (320, 240));
        for card in CARDS {
            for wanted in [(400, 300), (640, 8), (8, 8), (9, 333)] {
                let bytes = draw(card, wanted);
                let data = ImageData::from_bytes(bytes).unwrap();
                assert_eq!((data.width, data.height), wanted);
                assert!(data.bytes.len() < 2500, "{}", data.bytes.len());
                assert_eq!(Card::of(&data.bytes), Some(card));
                assert_eq!(Card::of(&data.bytes[..80]), None);
            }
        }
    }
}
