//! Taking a section of a number format code apart, and working out what its
//! pieces show together.

use super::code::{
    Body, Bottom, Condition, Exponent, Field, Fraction, Half, Language, Number, Part, Piece, Place,
    Section, Test, places,
};
use super::numerals::Numerals;

/// What a code is made of, before it is known what it shows.
#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(String),
    Value,
    General,
    Place(Place),
    Point,
    Comma,
    Percent,
    /// The bar of a fraction, and the number under it if that is given.
    Bar(Option<u32>),
    Exponent(char, bool),
    Field(Field),
}

/// Reads one section.
pub(super) struct Reader<'a> {
    chars: &'a [char],
    pub at: usize,
    tokens: Vec<Token>,
    condition: Option<Condition>,
    colour: Option<u8>,
    language: Language,
    numerals: Numerals,
    system: Option<Field>,
}

impl<'a> Reader<'a> {
    pub fn new(chars: &'a [char], at: usize) -> Self {
        Reader {
            chars,
            at,
            tokens: Vec::new(),
            condition: None,
            colour: None,
            language: Language::Unsaid,
            numerals: Numerals::Plain,
            system: None,
        }
    }

    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    /// Whether the code goes on with some text, in any case of its letters.
    fn starts(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(i, wanted)| {
            self.peek(i)
                .is_some_and(|c| c.eq_ignore_ascii_case(&wanted))
        })
    }

    fn text(&mut self, c: char) {
        if let Some(Token::Text(text)) = self.tokens.last_mut() {
            text.push(c);
        } else {
            self.tokens.push(Token::Text(c.into()));
        }
    }

    /// Takes a run of one letter and gives its length.
    fn run(&mut self, letter: char) -> usize {
        let from = self.at;
        while self
            .peek(0)
            .is_some_and(|c| c.eq_ignore_ascii_case(&letter))
        {
            self.at += 1;
        }
        self.at - from
    }

    /// Whether a digit's place or point came before, so that `E+` can be
    /// an exponent and `/` a fraction's bar.
    fn after_digits(&self) -> bool {
        self.tokens
            .iter()
            .any(|token| matches!(token, Token::Place(_) | Token::Point))
    }

    /// Reads up to the `;` that ends the section, or the end of the code.
    pub fn read(&mut self) -> Option<()> {
        while let Some(c) = self.peek(0) {
            match c {
                ';' => break,
                '"' => {
                    self.at += 1;
                    while let Some(c) = self.peek(0) {
                        self.at += 1;
                        if c == '"' {
                            break;
                        }
                        self.text(c);
                    }
                }
                // Excel's versions for East Asia also take `!`.
                '\\' | '!' => {
                    if let Some(next) = self.peek(1) {
                        self.text(next);
                    }
                    self.at += 2;
                }
                // The width of a character, shown as a space.
                '_' => {
                    self.text(' ');
                    self.at += 2;
                }
                // Repeated to fill the cell; not at all in text.
                '*' => self.at += 2,
                '[' => self.bracket()?,
                '@' => self.take(Token::Value, 1),
                '0' => self.take(Token::Place(Place::Zero), 1),
                '#' => self.take(Token::Place(Place::Hash), 1),
                '?' => self.take(Token::Place(Place::Space), 1),
                '.' => self.point()?,
                ',' => self.take(Token::Comma, 1),
                '%' => self.take(Token::Percent, 1),
                '/' if self.after_digits() => self.bar(),
                'E' | 'e' if self.after_digits() && matches!(self.peek(1), Some('+' | '-')) => {
                    let plus = self.peek(1) == Some('+');
                    self.take(Token::Exponent(c, plus), 2);
                }
                'G' | 'g' if self.starts("General") => self.take(Token::General, 7),
                // As Excel's Chinese version writes General.
                'G' | 'g' if self.starts("G/通用格式") => self.take(Token::General, 6),
                'A' | 'a' if self.starts("AM/PM") => self.field(Field::Half(Half::Long), 5),
                'A' | 'a' if self.starts("A/P") => {
                    let after = self.peek(2).unwrap_or('P');
                    self.field(Field::Half(Half::Short(c, after)), 3);
                }
                '上' if self.starts("上午/下午") => self.field(Field::Half(Half::Chinese), 5),
                'B' | 'b' if self.peek(1) == Some('1') => self.at += 2,
                // The calendar of the Hijra, which Kernova does not keep.
                'B' | 'b' if self.peek(1) == Some('2') => return None,
                'A' | 'a' | 'B' | 'b' | 'D' | 'd' | 'E' | 'e' | 'G' | 'g' | 'H' | 'h' | 'M'
                | 'm' | 'S' | 's' | 'Y' | 'y' => self.letters(c)?,
                c => {
                    self.text(c);
                    self.at += 1;
                }
            }
        }
        self.at = self.at.min(self.chars.len());
        Some(())
    }

    fn take(&mut self, token: Token, length: usize) {
        self.tokens.push(token);
        self.at += length;
    }

    fn field(&mut self, field: Field, length: usize) {
        self.take(Token::Field(field), length);
    }

    /// A run of a date or time letter.
    fn letters(&mut self, c: char) -> Option<()> {
        let n = self.run(c);
        let field = match c.to_ascii_lowercase() {
            'a' if n >= 3 => Field::Weekday(n),
            'a' => {
                for _ in 0..n {
                    self.text(c);
                }
                return Some(());
            }
            'b' => Field::Buddhist(n),
            'd' => Field::Day(n),
            'e' => Field::EraYear(n),
            'g' => Field::Era(n),
            'h' if n <= 2 => Field::Hour(n),
            'm' => Field::Month(n),
            's' if n <= 2 => Field::Second(n),
            'y' => Field::Year(n),
            _ => return None,
        };
        self.field(field, 0);
        Some(())
    }

    /// `.`: the decimal point, or with zeros after a time, parts of a
    /// second.
    fn point(&mut self) -> Option<()> {
        let of_time = |token: &Token| {
            matches!(
                token,
                Token::Field(
                    Field::Hour(_)
                        | Field::Second(_)
                        | Field::Hours(_)
                        | Field::Minutes(_)
                        | Field::Seconds(_)
                        | Field::Month(_)
                )
            )
        };
        if self.peek(1) == Some('0') && self.tokens.iter().any(of_time) {
            self.at += 1;
            let n = self.run('0');
            // Excel goes no further than thousandths.
            if n > 3 {
                return None;
            }
            self.field(Field::Fraction(n), 0);
        } else {
            self.take(Token::Point, 1);
        }
        Some(())
    }

    /// `/`: a fraction's bar if a number or places for one follow.
    fn bar(&mut self) {
        self.at += 1;
        if !self.peek(0).is_some_and(|c| matches!(c, '1'..='9')) {
            self.tokens.push(Token::Bar(None));
            return;
        }
        let mut under = 0u32;
        while let Some(digit) = self.peek(0).and_then(|c| c.to_digit(10)) {
            under = under.saturating_mul(10).saturating_add(digit);
            self.at += 1;
        }
        self.tokens.push(Token::Bar(Some(under)));
    }

    /// `[…]`: elapsed time, a currency and language, a condition, a colour
    /// or Chinese numerals.
    fn bracket(&mut self) -> Option<()> {
        let from = self.at + 1;
        let length = self.chars[from..].iter().position(|c| *c == ']')?;
        let inner: String = self.chars[from..from + length].iter().collect();
        self.at = from + length + 1;
        let lower = inner.to_ascii_lowercase();
        match lower.as_str() {
            "h" | "hh" => self.field(Field::Hours(length), 0),
            "m" | "mm" => self.field(Field::Minutes(length), 0),
            "s" | "ss" => self.field(Field::Seconds(length), 0),
            "dbnum1" => self.numerals = Numerals::Small,
            "dbnum2" => self.numerals = Numerals::Formal,
            "dbnum3" => self.numerals = Numerals::Wide,
            // Korean digits, which Kernova has no other use for.
            "dbnum4" => {}
            _ if inner.starts_with('$') => self.currency(&inner[1..]),
            _ if inner.starts_with(['<', '>', '=']) => self.condition = Some(condition(&inner)?),
            _ => self.colour = Some(colour(&lower)?),
        }
        Some(())
    }

    /// `[$¥-804]`: the text before the dash is shown, and the language
    /// after it is a number in hexadecimal or a name.
    fn currency(&mut self, inner: &str) {
        let (symbol, language) = inner.split_once('-').unwrap_or((inner, ""));
        for c in symbol.chars() {
            self.text(c);
        }
        let name = language.to_ascii_lowercase();
        let number = u32::from_str_radix(language, 16).ok();
        self.language = match (name.as_str(), number.map(|n| n & 0xffff)) {
            ("x-sysdate", _) | (_, Some(0xf800)) => {
                self.system = Some(Field::SystemDate);
                return;
            }
            ("x-systime", _) | (_, Some(0xf400)) => {
                self.system = Some(Field::SystemTime);
                return;
            }
            (_, Some(0x804 | 0x1004)) => Language::Chinese,
            (_, Some(0x404 | 0xc04 | 0x1404)) => Language::Taiwanese,
            (_, Some(0x411)) => Language::Japanese,
            (_, Some(0)) => return,
            (_, Some(_)) => Language::English,
            (name, None) => match name.split('-').collect::<Vec<_>>()[..] {
                ["zh", "tw" | "hk" | "mo" | "hant", ..] => Language::Taiwanese,
                ["zh", ..] => Language::Chinese,
                ["ja", ..] => Language::Japanese,
                [""] => return,
                _ => Language::English,
            },
        };
    }

    pub fn section(self, only: bool) -> Option<Section> {
        let shows_general = only || self.numerals != Numerals::Plain || self.colour.is_some();
        let body = if let Some(system) = self.system {
            // Whatever else the section says is for other programs.
            Body::Date(vec![Part::Field(system)])
        } else if self.tokens.is_empty() && (shows_general || self.condition.is_some()) {
            Body::General(String::new(), String::new())
        } else {
            body(self.tokens)?
        };
        Some(Section {
            condition: self.condition,
            colour: self.colour,
            language: self.language,
            numerals: self.numerals,
            body,
        })
    }
}

fn condition(inner: &str) -> Option<Condition> {
    let (test, rest) = [
        ("<>", Test::Not),
        ("<=", Test::LessOrEqual),
        (">=", Test::GreaterOrEqual),
        ("<", Test::Less),
        (">", Test::Greater),
        ("=", Test::Equal),
    ]
    .iter()
    .find_map(|(sign, test)| inner.strip_prefix(sign).map(|rest| (*test, rest.trim())))?;
    let limit = if rest.is_empty() {
        0.0
    } else {
        let number = rest
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'e' | b'E'));
        rest.parse()
            .ok()
            .filter(|n: &f64| number && n.is_finite())?
    };
    Some(Condition { test, limit })
}

/// A colour's number by its name in lower case, in English or as Excel's
/// Chinese version writes it.
fn colour(name: &str) -> Option<u8> {
    Some(match name {
        "black" | "黑色" => 1,
        "white" | "白色" => 2,
        "red" | "红色" => 3,
        "green" | "绿色" => 4,
        "blue" | "蓝色" => 5,
        "yellow" | "黄色" => 6,
        "magenta" | "洋红色" | "洋红" => 7,
        "cyan" | "蓝绿色" | "青色" => 8,
        _ => {
            let number = name
                .strip_prefix("color")
                .or_else(|| name.strip_prefix("颜色"))?;
            return number.trim().parse().ok().filter(|n| (1..=56).contains(n));
        }
    })
}

/// What a section's tokens show together.
fn body(tokens: Vec<Token>) -> Option<Body> {
    let is_field = |token: &Token| matches!(token, Token::Field(_));
    let any = |wanted: fn(&Token) -> bool| tokens.iter().any(wanted);
    if tokens.iter().any(is_field) {
        return date(tokens);
    }
    let digits = any(|token| matches!(token, Token::Place(_)));
    let general = any(|token| matches!(token, Token::General));
    if any(|token| matches!(token, Token::Value)) {
        // `0@` and `General@` are refused.
        if digits || general {
            return None;
        }
        return Some(Body::Text(
            tokens
                .into_iter()
                .map(|token| match token {
                    Token::Value => None,
                    other => Some(literal(other)),
                })
                .collect(),
        ));
    }
    if general {
        if digits {
            return None;
        }
        let at = tokens.iter().position(|t| *t == Token::General)?;
        let mut tokens = tokens;
        let after = tokens.split_off(at + 1);
        tokens.pop();
        return Some(Body::General(text_of(tokens), text_of(after)));
    }
    if !digits {
        return Some(Body::Literal(text_of(tokens)));
    }
    Some(match fraction(&tokens) {
        Some(fraction) => Body::Fraction(fraction),
        None => Body::Number(number(tokens)),
    })
}

/// A token shown as it is written.
fn literal(token: Token) -> String {
    match token {
        Token::Text(text) => text,
        Token::Point => ".".into(),
        Token::Comma => ",".into(),
        Token::Percent => "%".into(),
        Token::Bar(None) => "/".into(),
        Token::Bar(Some(under)) => format!("/{under}"),
        Token::Exponent(letter, plus) => {
            format!("{letter}{}", if plus { '+' } else { '-' })
        }
        _ => String::new(),
    }
}

fn text_of(tokens: Vec<Token>) -> String {
    tokens.into_iter().map(literal).collect()
}

fn number(tokens: Vec<Token>) -> Number {
    let mut number = Number::default();
    let mut commas = 0;
    // Commas after a digit's place part the thousands if another follows,
    // and else scale the number.
    let mut waiting = 0;
    let mut started = false;
    for token in tokens {
        let in_exponent = number.exponent.is_some();
        let piece = match token {
            Token::Point if !number.point && !in_exponent => {
                number.point = true;
                commas += std::mem::take(&mut waiting);
                continue;
            }
            Token::Exponent(letter, plus) if !in_exponent => {
                number.exponent = Some(Exponent {
                    letter,
                    plus,
                    pieces: Vec::new(),
                });
                continue;
            }
            Token::Comma if started => {
                waiting += 1;
                continue;
            }
            Token::Place(place) => {
                if waiting > 0 && !number.point && !in_exponent {
                    number.thousands = true;
                }
                waiting = 0;
                started = true;
                Piece::Place(place)
            }
            Token::Percent => {
                number.shift += 2;
                Piece::Text("%".into())
            }
            other => Piece::Text(literal(other)),
        };
        if let Some(exponent) = &mut number.exponent {
            exponent.pieces.push(piece);
        } else if number.point {
            number.decimals.push(piece);
        } else {
            number.whole.push(piece);
        }
    }
    commas += waiting;
    number.shift -= 3 * commas;
    if number.exponent.is_some() {
        // Excel's scientific formats pass over both.
        number.shift = 0;
    }
    if places(&number.whole) == 0 {
        // `.00` shows whole digits all the same.
        number.whole.push(Piece::Place(Place::Hash));
    }
    number
}

fn fraction(tokens: &[Token]) -> Option<Fraction> {
    let is_place = |token: &Token| matches!(token, Token::Place(_));
    let is_text = |token: &Token| matches!(token, Token::Text(_));
    // The first bar with places on both sides, text between or not.
    let (bar, under) = tokens.iter().enumerate().find_map(|(i, token)| {
        let Token::Bar(under) = token else {
            return None;
        };
        let over = tokens[..i].iter().rev().find(|t| !is_text(t))?;
        let follows = tokens[i + 1..].iter().find(|t| !is_text(t));
        (is_place(over) && (under.is_some() || follows.is_some_and(is_place)))
            .then_some((i, *under))
    })?;
    let top_end = tokens[..bar].iter().rposition(is_place)? + 1;
    let top_start = tokens[..top_end]
        .iter()
        .rposition(|t| !is_place(t))
        .map_or(0, |i| i + 1);
    let mut shift = 0;
    let mut pieces = |tokens: &[Token]| -> Vec<Piece> {
        tokens
            .iter()
            .filter(|token| **token != Token::Comma)
            .map(|token| match token {
                Token::Place(place) => Piece::Place(*place),
                Token::Percent => {
                    shift += 2;
                    Piece::Text("%".into())
                }
                other => Piece::Text(literal(other.clone())),
            })
            .collect()
    };
    let before = &tokens[..top_start];
    let thousands = before.contains(&Token::Comma);
    let (lead, whole) = match before.iter().rposition(is_place) {
        Some(last) => (
            String::new(),
            Some((
                pieces(&before[..=last]),
                text_of(before[last + 1..].to_vec()),
            )),
        ),
        None => (text_of(before.to_vec()), None),
    };
    let top = pieces(&tokens[top_start..top_end]);
    let mut around = text_of(tokens[top_end..bar].to_vec()) + "/";
    let mut end = bar + 1;
    let bottom = match under {
        Some(0) => return None,
        Some(under) => Bottom::Fixed(under),
        None => {
            let start = bar + 1 + tokens[bar + 1..].iter().position(is_place)?;
            around.push_str(&text_of(tokens[bar + 1..start].to_vec()));
            let places: Vec<Place> = tokens[start..]
                .iter()
                .map_while(|token| match token {
                    Token::Place(place) => Some(*place),
                    _ => None,
                })
                .collect();
            end = start + places.len();
            Bottom::Places(places)
        }
    };
    let tail = pieces(&tokens[end..])
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Place(_) => String::new(),
        })
        .collect();
    Some(Fraction {
        lead,
        whole,
        thousands,
        top,
        bar: around,
        bottom,
        tail,
        shift,
    })
}

fn date(tokens: Vec<Token>) -> Option<Body> {
    let mut parts = Vec::new();
    for token in tokens {
        parts.push(match token {
            Token::Field(field) => Part::Field(field),
            // Numbers and text cannot be shown beside a date.
            Token::Place(_) | Token::General | Token::Value => return None,
            other => Part::Text(literal(other)),
        });
    }
    let fields: Vec<(usize, Field)> = parts
        .iter()
        .enumerate()
        .filter_map(|(i, part)| match part {
            Part::Field(field) => Some((i, *field)),
            Part::Text(_) => None,
        })
        .collect();
    // An era alone is a letter Excel does not know.
    if fields
        .iter()
        .any(|(_, field)| matches!(field, Field::Era(_)))
        && !fields
            .iter()
            .any(|(_, field)| matches!(field, Field::EraYear(_)))
    {
        return None;
    }
    for (i, (at, field)) in fields.iter().enumerate() {
        let Field::Month(n @ 1..=2) = field else {
            continue;
        };
        let before = i.checked_sub(1).map(|i| fields[i].1);
        let after = fields.get(i + 1).map(|(_, field)| *field);
        if is_minute(before, after) {
            parts[*at] = Part::Field(Field::Minute(*n));
        }
    }
    // With `[h]`, `h` is all the hours too.
    for (elapsed, plain) in [
        (
            Field::Hours as fn(usize) -> Field,
            Field::Hour as fn(usize) -> Field,
        ),
        (Field::Minutes, Field::Minute),
        (Field::Seconds, Field::Second),
    ] {
        let shown = |field: &Field, of: fn(usize) -> Field| (1..=2).any(|n| *field == of(n));
        if fields.iter().any(|(_, field)| shown(field, elapsed)) {
            for part in &mut parts {
                if let Part::Field(field) = part
                    && let Some(n) = (1..=2).find(|n| *field == plain(*n))
                {
                    *field = elapsed(n);
                }
            }
        }
    }
    Some(Body::Date(parts))
}

/// Whether `m` between two fields is minutes and not a month: after hours
/// or before seconds, and between seconds and more of the time.
fn is_minute(before: Option<Field>, after: Option<Field>) -> bool {
    let seconds = |field| matches!(field, Some(Field::Second(_) | Field::Seconds(_)));
    let hours = |field| matches!(field, Some(Field::Hour(_) | Field::Hours(_)));
    hours(before) || seconds(after) || (seconds(before) && hours(after))
}
