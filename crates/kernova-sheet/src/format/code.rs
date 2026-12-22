//! Reading number format codes: `[Red]#,##0.00;(0.00)`.

use super::numerals::Numerals;
use super::read::Reader;

/// A code read, ready for showing values.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Code {
    /// The sections for numbers, up to three.
    pub numbers: Vec<Section>,
    /// The section for text.
    pub text: Option<Section>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Section {
    pub condition: Option<Condition>,
    /// Excel's number for the colour, 1 to 56.
    pub colour: Option<u8>,
    pub language: Language,
    pub numerals: Numerals,
    pub body: Body,
}

/// `[>=100]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Condition {
    pub test: Test,
    pub limit: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Test {
    Equal,
    Not,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
}

impl Condition {
    pub fn holds(self, x: f64) -> bool {
        match self.test {
            Test::Equal => x == self.limit,
            Test::Not => x != self.limit,
            Test::Less => x < self.limit,
            Test::LessOrEqual => x <= self.limit,
            Test::Greater => x > self.limit,
            Test::GreaterOrEqual => x >= self.limit,
        }
    }

    /// Whether only negative numbers meet it.
    pub fn is_negative(self) -> bool {
        match self.test {
            Test::Less => self.limit <= 0.0,
            Test::LessOrEqual | Test::Equal => self.limit < 0.0,
            _ => false,
        }
    }

    /// Whether every number that does not meet it is negative (or 0, which
    /// has no sign to show).
    pub fn leaves_negative(self) -> bool {
        matches!(self.test, Test::Greater | Test::GreaterOrEqual) && self.limit == 0.0
    }
}

/// Whose names of months, days and halves of the day are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Language {
    /// Not said: Excel's Chinese version shows `aaaa` in Chinese and
    /// `dddd` and `mmmm` in English.
    #[default]
    Unsaid,
    English,
    Chinese,
    Taiwanese,
    Japanese,
}

/// What a section shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Body {
    /// The same whatever the value.
    Literal(String),
    /// The number as General shows it, with text before and after.
    General(String, String),
    /// `@`: the text itself, each `None` standing for it.
    Text(Vec<Option<String>>),
    Number(Number),
    Fraction(Fraction),
    Date(Vec<Part>),
}

/// A digit's place: `0` always shows one, `#` only one that counts, and
/// `?` a space instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Zero,
    Hash,
    Space,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Piece {
    Place(Place),
    Text(String),
}

/// How many digits some pieces have places for.
pub(super) fn places(pieces: &[Piece]) -> i32 {
    pieces
        .iter()
        .filter(|piece| matches!(piece, Piece::Place(_)))
        .count() as i32
}

pub(super) fn has(pieces: &[Piece], place: Place) -> bool {
    pieces.contains(&Piece::Place(place))
}

/// Digits with text around and between them: `000-00`, `#,##0.00`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Number {
    pub whole: Vec<Piece>,
    pub point: bool,
    pub decimals: Vec<Piece>,
    pub exponent: Option<Exponent>,
    /// Commas between the thousands.
    pub thousands: bool,
    /// The number is shown times this power of ten: 2 for each `%`, -3 for
    /// each comma after the digits.
    pub shift: i32,
}

/// `E+00`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Exponent {
    pub letter: char,
    /// `E+` shows the sign of either; `E-` only a minus.
    pub plus: bool,
    pub pieces: Vec<Piece>,
}

/// `# ?/?`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fraction {
    pub lead: String,
    /// The whole part and the text between it and the fraction; without it
    /// the fraction may be more than 1.
    pub whole: Option<(Vec<Piece>, String)>,
    pub thousands: bool,
    pub top: Vec<Piece>,
    /// The bar, with any text around it.
    pub bar: String,
    pub bottom: Bottom,
    pub tail: String,
    pub shift: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Bottom {
    Places(Vec<Place>),
    /// `# ?/8`.
    Fixed(u32),
}

/// A part of a date or time.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Part {
    Text(String),
    Field(Field),
}

/// A date or time field; the numbers are how often its letter stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Year(usize),
    /// `e`: the year of the era in Japan and Taiwan, else the year.
    EraYear(usize),
    /// `g`: the era's name.
    Era(usize),
    /// `b`: the year Thailand counts.
    Buddhist(usize),
    Month(usize),
    Day(usize),
    /// `aaa` for 一 and `aaaa` for 星期一.
    Weekday(usize),
    Hour(usize),
    Minute(usize),
    Second(usize),
    /// `.00`, parts of a second.
    Fraction(usize),
    /// `[h]`, `[m]` and `[s]`: all the time there is, in one unit.
    Hours(usize),
    Minutes(usize),
    Seconds(usize),
    Half(Half),
    /// `[$-F800]` and `[$-F400]`: the date and the time as the system
    /// writes them.
    SystemDate,
    SystemTime,
}

/// How the half of the day is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Half {
    /// `AM/PM`.
    Long,
    /// `A/P` as its letters are written.
    Short(char, char),
    /// `上午/下午`.
    Chinese,
}

impl Code {
    /// Reads a code, or `None` if Excel would refuse it.
    pub fn read(code: &str) -> Option<Code> {
        let mut sections = Vec::new();
        let chars: Vec<char> = code.chars().collect();
        let mut at = 0;
        loop {
            let mut reader = Reader::new(&chars, at);
            reader.read()?;
            at = reader.at;
            let more = at < chars.len();
            // A code's last empty section still hides what it is for, but a
            // single one shows General.
            sections.push(reader.section(sections.is_empty() && !more)?);
            if !more {
                break;
            }
            at += 1;
        }
        if sections.len() > 4 {
            return None;
        }
        // The fourth section is for text, and an earlier last one if it
        // has an `@`.
        let for_text = sections.len() == 4
            || matches!(sections.last(), Some(last) if matches!(last.body, Body::Text(_)));
        let text = if for_text { sections.pop() } else { None };
        Some(Code {
            numbers: sections,
            text,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_find_their_use() {
        let code = Code::read("0;(0);-;@").unwrap();
        assert_eq!((code.numbers.len(), code.text.is_some()), (3, true));
        let code = Code::read("yyyy/m/d;@").unwrap();
        assert_eq!((code.numbers.len(), code.text.is_some()), (1, true));
        assert!(Code::read("0;0;0;0;0").is_none());
        assert!(Code::read("\"a;b\";0\\;0").is_some_and(|code| code.numbers.len() == 2));
    }

    #[test]
    fn refuses_what_excel_refuses() {
        for code in [
            "[foo]0",
            "[",
            "[h",
            "0 kg",
            "0 EUR",
            "hhh",
            "[Color99]0",
            "yyyy0",
            "G3",
        ] {
            assert_eq!(Code::read(code), None, "{code}");
        }
        for code in ["0 元", "[红色]0", "[颜色10]0", "0!%", "[=1]\"a\"", "0\"abc"] {
            assert!(Code::read(code).is_some(), "{code}");
        }
    }
}
