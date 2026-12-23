//! Text that stands for a number, a date or a time, as Excel for China
//! reads it: `"12"+1`, `VALUE("¥1,234")`, `DATEVALUE("1月15日")`, and what is
//! typed into a cell.

mod moment;

use moment::moment;

/// What a text was read as.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reading {
    pub value: f64,
    /// The time of day alone, if it is a date or a time and not a plain
    /// number. Taken from the value it would lose some of its digits.
    pub time: Option<f64>,
    /// The number format Excel gives a cell this is typed into, if any.
    pub format: Option<&'static str>,
    /// Whether it is a date without a year, which might as well be
    /// something else: `1-2`, `MARCH1`.
    pub no_year: bool,
}

/// The number a piece of text stands for where a number is needed.
pub(crate) fn number_in(text: &str) -> Option<f64> {
    read(text).map(|reading| reading.value)
}

/// The day and the time of day a piece of text stands for; not a plain
/// number.
pub(crate) fn date_in(text: &str) -> Option<(f64, f64)> {
    let reading = read(text)?;
    Some((reading.value.floor(), reading.time?))
}

/// No number or date is longer than this many bytes.
const LONGEST: usize = 1000;

/// Reads a text as a number, a date or a time.
pub(crate) fn read(text: &str) -> Option<Reading> {
    let text = text.trim_matches(|c: char| c.is_ascii_whitespace() || c == '\u{3000}');
    // Most texts are words, and need not be looked at any further.
    if text.len() > LONGEST || !text.chars().next().is_some_and(may_begin) {
        return None;
    }
    let chars: Vec<char> = text.chars().map(narrow).collect();
    if !chars.iter().any(char::is_ascii_digit) {
        return None;
    }
    number(&chars).or_else(|| moment(&chars))
}

/// Whether a number or a date can begin with a character.
fn may_begin(c: char) -> bool {
    let c = narrow(c);
    c.is_ascii_alphanumeric()
        || matches!(
            c,
            '+' | '-' | '.' | '(' | '%' | '¥' | '$' | '€' | '上' | '下'
        )
}

/// The usual form of a full-width character, as Chinese keyboards type
/// them.
fn narrow(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => {
            char::from_u32(u32::from(c) - 0xff01 + u32::from('!')).unwrap_or(c)
        }
        '\u{3000}' => ' ',
        '￥' => '¥',
        _ => c,
    }
}

/// Goes through a text's characters.
#[derive(Clone, Copy)]
struct Scan<'a> {
    chars: &'a [char],
    at: usize,
}

impl<'a> Scan<'a> {
    fn new(chars: &'a [char]) -> Self {
        Scan { chars, at: 0 }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn done(&self) -> bool {
        self.at >= self.chars.len()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        self.at += usize::from(found);
        found
    }

    /// Takes a word, in any case of its letters.
    fn eat_word(&mut self, word: &str) -> bool {
        let length = word.chars().count();
        let found = self.chars[self.at..].len() >= length
            && self.chars[self.at..]
                .iter()
                .zip(word.chars())
                .all(|(a, b)| a.eq_ignore_ascii_case(&b));
        if found {
            self.at += length;
        }
        found
    }

    /// Passes over spaces, and tells whether there were any.
    fn spaces(&mut self) -> bool {
        let from = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
        self.at > from
    }

    /// The digits from here on.
    fn digits(&mut self) -> &'a [char] {
        let from = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        &self.chars[from..self.at]
    }

    /// A whole number of at most four digits, and how many it has.
    fn small(&mut self) -> Option<(u32, usize)> {
        let digits = self.digits();
        if digits.is_empty() || digits.len() > 4 {
            return None;
        }
        Some((value_of(digits), digits.len()))
    }

    /// Tries to read something and stays here if it is not there.
    fn attempt<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let from = self.at;
        let found = read(self);
        if found.is_none() {
            self.at = from;
        }
        found
    }
}

fn value_of(digits: &[char]) -> u32 {
    digits.iter().fold(0u32, |n, c| {
        n.saturating_mul(10)
            .saturating_add(c.to_digit(10).unwrap_or(0))
    })
}

/// The digits of a number.
struct Digits {
    value: f64,
    /// With commas between the thousands.
    grouped: bool,
    decimals: bool,
    /// Whole digits only, so that a fraction may follow.
    whole: bool,
    /// With `E` and a power of ten.
    scientific: bool,
}

/// A number with what may stand around it: `-1,234.5`, `¥5`, `(12)`,
/// `12%`, `1 1/2`.
fn number(chars: &[char]) -> Option<Reading> {
    let mut scan = Scan::new(chars);
    let (mut sign, mut open, mut percent, mut currency) = (None, false, false, None);
    loop {
        scan.spaces();
        let c = scan.peek()?;
        match c {
            '-' | '+' if sign.is_none() && !open => sign = Some(c),
            '(' if sign.is_none() && !open => open = true,
            '%' if !percent => percent = true,
            '¥' | '$' | '€' if currency.is_none() => currency = Some(c),
            _ => break,
        }
        scan.at += 1;
    }
    let digits = digits(&mut scan)?;
    let mut x = digits.value;
    let under = if digits.whole {
        scan.attempt(fraction)
    } else {
        None
    };
    if let Some((part, _)) = under {
        x += part;
    }
    let mut closed = !open;
    loop {
        scan.spaces();
        match scan.peek() {
            None => break,
            Some('%') if !percent => percent = true,
            Some(')') if !closed => closed = true,
            _ => return None,
        }
        scan.at += 1;
    }
    if !closed || !x.is_finite() {
        return None;
    }
    if open || sign == Some('-') {
        x = -x;
    }
    if percent {
        x /= 100.0;
    }
    let format = match (percent, currency, digits.decimals) {
        (true, _, false) => Some("0%"),
        (true, _, true) => Some("0.00%"),
        (_, Some('¥'), false) => Some("\"¥\"#,##0;[Red]\"¥\"\\-#,##0"),
        (_, Some('¥'), true) => Some("\"¥\"#,##0.00;[Red]\"¥\"\\-#,##0.00"),
        (_, Some('$'), false) => Some("[$$-409]#,##0;[Red]\\-[$$-409]#,##0"),
        (_, Some('$'), true) => Some("[$$-409]#,##0.00;[Red]\\-[$$-409]#,##0.00"),
        (_, Some(_), false) => Some("[$€-2]\\ #,##0;[Red]\\-[$€-2]\\ #,##0"),
        (_, Some(_), true) => Some("[$€-2]\\ #,##0.00;[Red]\\-[$€-2]\\ #,##0.00"),
        (_, None, decimals) if digits.grouped => Some(if decimals { "#,##0.00" } else { "#,##0" }),
        _ if digits.scientific => Some("0.00E+00"),
        _ => under.map(|(_, under)| match under {
            ..10 => "# ?/?",
            10..100 => "# ??/??",
            _ => "# ???/???",
        }),
    };
    Some(Reading {
        value: x,
        time: None,
        format,
        no_year: false,
    })
}

/// How many digits Excel reads; the rest are taken as zeros.
pub(super) const PRECISION: usize = 15;

/// Digits as Excel reads them, those past the fifteenth taken as zeros.
pub(crate) fn cut(digits: &str) -> String {
    let mut kept = 0;
    digits
        .chars()
        .map(|c| {
            if c.is_ascii_digit() && (kept > 0 || c != '0') {
                kept += 1;
            }
            if c.is_ascii_digit() && kept > PRECISION {
                '0'
            } else {
                c
            }
        })
        .collect()
}

/// `1,234.5e-3`.
fn digits(scan: &mut Scan) -> Option<Digits> {
    let mut plain = String::new();
    let first = scan.digits();
    plain.extend(first);
    let mut grouped = false;
    if (1..=3).contains(&first.len()) {
        // Commas must group three digits each.
        while scan.peek() == Some(',') {
            scan.at += 1;
            let group = scan.digits();
            if group.len() != 3 {
                return None;
            }
            plain.extend(group);
            grouped = true;
        }
    }
    let point = scan.eat('.');
    let mut decimals = false;
    if point {
        plain.push('.');
        let part = scan.digits();
        decimals = !part.is_empty();
        plain.extend(part);
    }
    if !plain.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut plain = cut(&plain);
    let exponent = scan.attempt(|scan| {
        if !(scan.eat('e') || scan.eat('E')) {
            return None;
        }
        let minus = scan.eat('-');
        if !minus {
            scan.eat('+');
        }
        let digits = scan.digits();
        (!digits.is_empty()).then(|| (minus, value_of(digits)))
    });
    if let Some((minus, power)) = exponent {
        plain.push_str(&format!("e{}{power}", if minus { "-" } else { "" }));
    }
    let value: f64 = plain.parse().ok()?;
    value.is_finite().then_some(Digits {
        value,
        grouped,
        decimals,
        whole: !point && exponent.is_none() && !first.is_empty(),
        scientific: exponent.is_some(),
    })
}

/// ` 1/2` after a whole number: its value and what is under the bar.
fn fraction(scan: &mut Scan) -> Option<(f64, u32)> {
    if !scan.spaces() {
        return None;
    }
    let over = scan.digits();
    scan.spaces();
    if over.is_empty() || !scan.eat('/') {
        return None;
    }
    scan.spaces();
    let under = scan.digits();
    let (top, bottom) = (value_of(over), value_of(under));
    // As far as Excel's fractions go.
    let fits = |n: u32| n <= 32_767;
    (fits(top) && fits(bottom) && bottom > 0).then(|| (f64::from(top) / f64::from(bottom), bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(text: &str) -> Option<f64> {
        crate::formula::fix_clock(Some(46378.645833333336));
        number_in(text)
    }

    #[test]
    fn numbers() {
        for (text, expected) in [
            ("12", 12.0),
            (" -1,234.5 ", -1234.5),
            ("+5", 5.0),
            (".5", 0.5),
            ("5.", 5.0),
            ("1e3", 1000.0),
            ("1.5E-2", 0.015),
            ("50%", 0.5),
            ("12 %", 0.12),
            ("%12", 0.12),
            ("(12)", -12.0),
            ("(12%)", -0.12),
            ("(12)%", -0.12),
            ("¥1,234.50", 1234.5),
            ("￥5", 5.0),
            ("-¥5", -5.0),
            ("¥-5", -5.0),
            ("(¥5)", -5.0),
            ("$ 5", 5.0),
            ("€5", 5.0),
            ("１２３．５", 123.5),
            ("1 1/2", 1.5),
            ("-1 1/2", -1.5),
            ("0 4/2", 2.0),
            ("1234567890123456789", 1234567890123450000.0),
        ] {
            assert_eq!(value(text), Some(expected), "{text}");
        }
        for text in [
            "", "-", "abc", "12,34", "1,2345", "1.2.3", "--5", "(5", "5)", "-(5)", "5 5", "1e",
            "1e400", "\u{a0}5", "¥", "5%%", "1 1/0", "½", "1/2/", "%", "£5", "5-", "0x10", "inf",
            "NaN",
        ] {
            assert_eq!(value(text), None, "{text}");
        }
    }

    #[test]
    fn dates() {
        for (text, expected) in [
            ("2024/1/15", 45306.0),
            ("2024-1-15", 45306.0),
            ("2024-01-15", 45306.0),
            ("2024 / 1 / 15", 45306.0),
            ("２０２４／１／１５", 45306.0),
            ("2024年1月15日", 45306.0),
            ("24年1月15日", 45306.0),
            ("2024年1月", 45292.0),
            ("2024/1", 45292.0),
            ("1/2024", 45292.0),
            ("1/15/2024", 45306.0),
            ("24/1/15", 45306.0),
            ("29-1-1", 47119.0),
            ("30-1-1", 10959.0),
            // The clock of the tests is in 2026.
            ("1/15", 46037.0),
            ("1-15", 46037.0),
            ("1月15日", 46037.0),
            ("15-Jan-2024", 45306.0),
            ("15-Jan-24", 45306.0),
            ("15 January 2024", 45306.0),
            ("Jan 15, 2024", 45306.0),
            ("2024-Jan-15", 45306.0),
            ("Jan 2024", 45292.0),
            ("15-Jan", 46037.0),
            ("Jan-15", 46037.0),
            ("Jan-50", 18264.0),
            ("MARCH1", 46082.0),
            ("SEPT2", 46267.0),
            ("1900/1/1", 1.0),
            ("1900-2-29", 60.0),
            ("9999-12-31", 2958465.0),
            ("2024/1/15 8:30", 45306.354166666664),
            ("2024-01-15T08:30:00", 45306.354166666664),
            ("2024年1月15日 下午8:30", 45306.854166666664),
            ("2024年1月15日8时30分", 45306.354166666664),
            ("8:30 2024/1/15", 45306.354166666664),
            ("Jan 15 8:30", 46037.354166666664),
            ("2024/1/15 24:00", 45307.0),
        ] {
            assert_eq!(value(text), Some(expected), "{text}");
        }
        for text in [
            "2024/13/1",
            "2023-02-30",
            "2024/2/30",
            "1899/12/31",
            "10000/1/1",
            "2024/1/0",
            "0/1/2024",
            "2024.1.15",
            "2024年",
            "2024年1月15",
            "1月",
            "13月1日",
            "124/1/1",
            "2024-1/15",
            "2024/1/15/",
            "2024/1/15 25:60",
            "Janu 5",
            "5 Janx",
            "2024/1/158:30",
            "32 Jan",
            "Feb 30 2024",
        ] {
            assert_eq!(value(text), None, "{text}");
        }
    }

    #[test]
    fn times() {
        for (text, seconds) in [
            ("8:30", 30_600.0),
            ("8:", 28_800.0),
            ("8:30:", 30_600.0),
            ("8:30:15", 30_615.0),
            ("8:30:15.5", 30_615.5),
            ("8 : 30", 30_600.0),
            ("10:20.5", 620.5),
            ("8:30 AM", 30_600.0),
            ("8:30 pm", 73_800.0),
            ("8:30 p", 73_800.0),
            ("12:00 AM", 0.0),
            ("12:30 PM", 45_000.0),
            ("8 PM", 72_000.0),
            ("上午8:30", 30_600.0),
            ("下午 8:30", 73_800.0),
            ("8时30分", 30_600.0),
            ("8时30分15秒", 30_615.0),
            ("下午8时", 72_000.0),
            ("25:30", 91_800.0),
            ("8:75", 33_300.0),
            ("9999:59:59", 35_999_999.0),
        ] {
            assert_eq!(value(text), Some(seconds / 86_400.0), "{text}");
        }
        for text in [
            "25:60",
            "13:00 PM",
            "下午13:00",
            "8:30PM",
            "8:30 XM",
            "10000:00",
            "-8:30",
            "8;30",
            "0830:00",
            "1:2:3:4",
            "上午",
            "8:60 PM",
        ] {
            assert_eq!(value(text), None, "{text}");
        }
    }

    #[test]
    fn tells_dates_from_numbers() {
        assert_eq!(date_in("100"), None);
        assert_eq!(date_in("10.5"), None);
        assert_eq!(date_in("8:30"), Some((0.0, 8.5 / 24.0)));
        assert_eq!(date_in("2024/1/15 8:30"), Some((45306.0, 8.5 / 24.0)));
    }
}
