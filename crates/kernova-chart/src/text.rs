//! Text on charts: broken into lines, measured, and placed at any turn.

use crate::model::{Run, TextLook};
use crate::picture::{Ink, Mark, Part};
use kernova_drawing::canvas::{Font, Fonts, TextSize};
use kernova_drawing::{Affine, Color, Rect};

/// How a piece of text is written, everything said.
#[derive(Clone, Debug, PartialEq)]
pub struct Hand {
    pub font: Font,
    pub color: Color,
}

impl Hand {
    /// From a look, with what it does not say from the theme's fonts and
    /// `size`.
    pub fn new(look: &TextLook, fonts: (&str, &str), size: f32, color: Color) -> Self {
        Hand {
            font: Font {
                family: look.family.clone().unwrap_or_else(|| fonts.0.to_owned()),
                east_asian: look
                    .east_asian
                    .clone()
                    .unwrap_or_else(|| fonts.1.to_owned()),
                size: look.size.unwrap_or(size).clamp(1.0, 400.0),
                bold: look.bold.unwrap_or(false),
                italic: look.italic.unwrap_or(false),
            },
            color: look.color.unwrap_or(color),
        }
    }
}

struct Piece {
    text: String,
    hand: Hand,
    size: TextSize,
}

#[derive(Default)]
struct Line {
    pieces: Vec<Piece>,
    width: f32,
    ascent: f32,
    descent: f32,
}

/// Lines of text, ready to place.
#[derive(Default)]
pub struct Block {
    lines: Vec<Line>,
    pub width: f32,
    pub height: f32,
}

/// Which edge lines are flush with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flush {
    Left,
    Center,
    Right,
}

/// Whether a line may be broken before `letter`, after `previous`.
fn can_break(previous: char, letter: char) -> bool {
    const NOT_FIRST: &str = "，。、；：？！）》」』】〉”’％…,.;:?!)]}%";
    const NOT_LAST: &str = "（《「『【〈“‘([{";
    let wide = |c: char| matches!(u32::from(c), 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF);
    if NOT_FIRST.contains(letter) || NOT_LAST.contains(previous) {
        return false;
    }
    previous.is_whitespace() || matches!(previous, '-' | '/') || wide(previous) || wide(letter)
}

impl Block {
    /// One hand's text, broken where it says and where it passes `room`.
    pub fn of(text: &str, hand: &Hand, room: f32, fonts: &dyn Fonts) -> Block {
        Block::of_pieces([(text.to_owned(), hand.clone())], room, fonts)
    }

    /// Runs of a title, each in its own look over `under`.
    pub fn of_runs(
        runs: &[Run],
        under: &TextLook,
        theme: (&str, &str),
        size: f32,
        color: Color,
        room: f32,
        fonts: &dyn Fonts,
    ) -> Block {
        Block::of_pieces(
            runs.iter().map(|run| {
                let hand = Hand::new(&run.look.over(under), theme, size, color);
                (run.text.clone(), hand)
            }),
            room,
            fonts,
        )
    }

    fn of_pieces(
        pieces: impl IntoIterator<Item = (String, Hand)>,
        room: f32,
        fonts: &dyn Fonts,
    ) -> Block {
        let mut lines = vec![Line::default()];
        for (text, hand) in pieces {
            for (i, paragraph) in text.split('\n').enumerate() {
                if i > 0 {
                    lines.push(Line::default());
                }
                let mut rest = paragraph;
                while let Some(line) = lines.last_mut() {
                    let left = room - line.width;
                    let taken = fitting(rest, &hand.font, left, line.pieces.is_empty(), fonts);
                    let (now, later) = rest.split_at(taken);
                    let now = if later.is_empty() {
                        now
                    } else {
                        now.trim_end()
                    };
                    if !now.is_empty() || paragraph.is_empty() {
                        let size = fonts.measure(now, &hand.font);
                        line.width += size.width;
                        line.ascent = line.ascent.max(size.ascent);
                        line.descent = line.descent.max(size.descent);
                        line.pieces.push(Piece {
                            text: now.to_owned(),
                            hand: hand.clone(),
                            size,
                        });
                    }
                    if later.is_empty() {
                        break;
                    }
                    rest = later;
                    lines.push(Line::default());
                }
            }
        }
        let mut block = Block {
            width: lines.iter().map(|line| line.width).fold(0.0, f32::max),
            height: lines.iter().map(|line| line.ascent + line.descent).sum(),
            lines,
        };
        if !block.width.is_finite() || !block.height.is_finite() {
            block = Block::default();
        }
        block
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Whether every line is within `room`: a word longer than it is not.
    pub fn fits(&self, room: f32) -> bool {
        self.width <= room + 0.01
    }

    /// The box it takes when turned clockwise about its middle.
    pub fn turned_size(&self, degrees: f32) -> (f32, f32) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        (
            self.width * cos.abs() + self.height * sin.abs(),
            self.width * sin.abs() + self.height * cos.abs(),
        )
    }

    /// Places it turned about its middle, which is put at `(x, y)`.
    pub fn place(
        self,
        part: Part,
        (x, y): (f32, f32),
        degrees: f32,
        flush: Flush,
        marks: &mut Vec<Mark>,
    ) {
        let middle = Affine::translate(x, y)
            .then(Affine::rotate(degrees))
            .then(Affine::translate(-self.width / 2.0, -self.height / 2.0));
        let mut top = 0.0;
        for line in self.lines {
            let mut left = match flush {
                Flush::Left => 0.0,
                Flush::Center => (self.width - line.width) / 2.0,
                Flush::Right => self.width - line.width,
            };
            let baseline = top + line.ascent;
            for piece in line.pieces {
                let width = piece.size.width;
                if !piece.text.trim().is_empty() {
                    marks.push(Mark {
                        part,
                        ink: Ink::Text {
                            text: piece.text,
                            font: piece.hand.font,
                            color: piece.hand.color,
                            place: middle.then(Affine::translate(left, baseline)),
                            size: piece.size,
                        },
                        clip: None,
                    });
                }
                left += width;
            }
            top += line.ascent + line.descent;
        }
    }

    /// Places it upright with its box's top left corner at `(x, y)`.
    pub fn place_at(self, part: Part, x: f32, y: f32, flush: Flush, marks: &mut Vec<Mark>) {
        let middle = (x + self.width / 2.0, y + self.height / 2.0);
        self.place(part, middle, 0.0, flush, marks);
    }

    pub fn rect_at(&self, (x, y): (f32, f32), degrees: f32) -> Rect {
        let (width, height) = self.turned_size(degrees);
        Rect::new(x - width / 2.0, y - height / 2.0, width, height)
    }
}

/// How many bytes of `text` go on a line with `room` left: all of it, up to
/// a break, or, on an empty line, a whole word however long.
fn fitting(text: &str, font: &Font, room: f32, empty: bool, fonts: &dyn Fonts) -> usize {
    if room.is_infinite() || fonts.measure(text, font).width <= room {
        return text.len();
    }
    let mut breaks: Vec<usize> = Vec::new();
    let mut previous = None;
    for (at, letter) in text.char_indices() {
        if let Some(previous) = previous
            && can_break(previous, letter)
        {
            breaks.push(at);
        }
        previous = Some(letter);
    }
    let fits = |at: &usize| fonts.measure(text[..*at].trim_end(), font).width <= room;
    let count = breaks.partition_point(fits);
    match count.checked_sub(1) {
        Some(last) => breaks[last],
        None if empty => breaks.first().copied().unwrap_or(text.len()),
        None => 0,
    }
}

/// `text` cut off with an ellipsis where it passes `room`.
pub fn shortened(text: &str, font: &Font, room: f32, fonts: &dyn Fonts) -> String {
    if fonts.measure(text, font).width <= room {
        return text.to_owned();
    }
    let ends: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let with_dots = |at: usize| format!("{}…", text[..at].trim_end());
    let fits = |at: &usize| fonts.measure(&with_dots(*at), font).width <= room;
    let count = ends.partition_point(fits);
    with_dots(count.checked_sub(1).map_or(0, |last| ends[last]))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Every letter half as wide as it is high, Chinese ones as wide.
    pub(crate) struct Even;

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

    fn hand() -> Hand {
        Hand::new(&TextLook::default(), ("A", "B"), 10.0, Color::BLACK)
    }

    fn lines(text: &str, room: f32) -> Vec<String> {
        Block::of(text, &hand(), room, &Even)
            .lines
            .iter()
            .map(|line| {
                line.pieces
                    .iter()
                    .map(|piece| piece.text.as_str())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn lines_break_between_words_and_chinese_letters() {
        assert_eq!(lines("one two three", 40.0), ["one two", "three"]);
        assert_eq!(lines("extraordinary day", 30.0), ["extraordinary", "day"]);
        assert_eq!(lines("销售收入，今年", 40.0), ["销售收", "入，今年"]);
        assert_eq!(lines("a\n\nb", 100.0), ["a", "", "b"]);
    }

    #[test]
    fn long_text_ends_in_dots() {
        let font = hand().font;
        assert_eq!(shortened("abcdefgh", &font, 30.0, &Even), "abcd…");
        assert_eq!(shortened("abc", &font, 30.0, &Even), "abc");
        assert_eq!(shortened("abc", &font, 1.0, &Even), "…");
    }

    #[test]
    fn turned_text_takes_the_box_it_needs() {
        let block = Block::of("abcd", &hand(), f32::INFINITY, &Even);
        let (width, height) = block.turned_size(-90.0);
        assert!((width - 12.0).abs() < 0.01 && (height - 20.0).abs() < 0.01);
        let mut marks = Vec::new();
        block.place(Part::Title, (50.0, 50.0), -90.0, Flush::Center, &mut marks);
        let bounds = marks[0].bounds().unwrap();
        assert!((bounds.x - 44.0).abs() < 0.01 && (bounds.y - 40.0).abs() < 0.01);
    }
}
