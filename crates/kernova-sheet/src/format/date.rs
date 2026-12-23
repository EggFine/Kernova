//! Showing dates and times.

use super::calendar::{clock, serial_to_date, takes_negatives, weekday};
use super::code::{Field, Half, Language, Part};
use super::numerals::Numerals;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const CHINESE_MONTHS: [&str; 12] = [
    "一月",
    "二月",
    "三月",
    "四月",
    "五月",
    "六月",
    "七月",
    "八月",
    "九月",
    "十月",
    "十一月",
    "十二月",
];
const CHINESE_DAYS: [&str; 7] = ["日", "一", "二", "三", "四", "五", "六"];
const JAPANESE_DAYS: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];

/// The eras of Japan: the serial number of the first day, the name and its
/// letter.
const ERAS: [(f64, &str, &str, i64); 5] = [
    (43_586.0, "令和", "R", 2019),
    (32_516.0, "平成", "H", 1989),
    (9_856.0, "昭和", "S", 1926),
    (4_595.0, "大正", "T", 1912),
    (0.0, "明治", "M", 1868),
];

/// The parts of a date and time a format can show.
struct Moment {
    serial_day: f64,
    year: i64,
    month: u32,
    day: u32,
    weekday: usize,
    /// The time of day in parts of a second, `10^places` of them.
    parts: u64,
    places: u32,
}

impl Moment {
    /// The whole seconds since midnight.
    fn seconds(&self) -> u64 {
        self.parts / 10u64.pow(self.places)
    }

    fn hour(&self) -> u64 {
        self.seconds() / 3600
    }
}

/// A serial number as a date format shows it, or `None` if it is not a day
/// of Excel's calendar.
pub(super) fn write(
    parts: &[Part],
    serial: f64,
    language: Language,
    numerals: Numerals,
) -> Option<String> {
    if serial < 0.0 && takes_negatives() {
        let text = write(parts, -serial, language, numerals)?;
        return Some(format!("-{text}"));
    }
    let fields = || {
        parts.iter().filter_map(|part| match part {
            Part::Field(field) => Some(*field),
            Part::Text(_) => None,
        })
    };
    // Rounded to the last part of a second there is a place for.
    let places = fields()
        .map(|field| match field {
            Field::Fraction(n) => n as u32,
            _ => 0,
        })
        .max()
        .unwrap_or(0);
    serial_to_date(serial)?;
    let (day, time) = clock(serial, places);
    let (year, month, date) = serial_to_date(day)?;
    let moment = Moment {
        serial_day: day,
        year,
        month,
        day: date,
        weekday: weekday(day)? as usize,
        parts: time,
        places,
    };
    let halves = fields().any(|field| matches!(field, Field::Half(_)));
    let mut out = String::with_capacity(20);
    for part in parts {
        match part {
            Part::Text(text) => out.push_str(text),
            Part::Field(field) => moment.write(*field, halves, language, numerals, &mut out),
        }
    }
    Some(out)
}

impl Moment {
    fn write(
        &self,
        field: Field,
        halves: bool,
        language: Language,
        numerals: Numerals,
        out: &mut String,
    ) {
        let year = |year: i64, n: usize, out: &mut String| {
            let year = year.max(0) as u64;
            if n <= 2 {
                numerals.digits(year % 100, 2, out);
            } else {
                numerals.digits(year, 4, out);
            }
        };
        let two = |value: u64, n: usize, out: &mut String| numerals.clock(value, n.min(2), out);
        let days = self.serial_day as u64;
        match field {
            Field::Year(n) => year(self.year, n, out),
            Field::Buddhist(n) => year(self.year + 543, n, out),
            Field::EraYear(n) => match self.era(language) {
                Some((_, year)) => two(year, n, out),
                None => numerals.digits(self.year as u64, 1, out),
            },
            Field::Era(n) => {
                if let Some((names, _)) = self.era(language) {
                    out.push_str(names[n.clamp(1, 3) - 1]);
                }
            }
            Field::Month(n @ 1..=2) => two(u64::from(self.month), n, out),
            Field::Month(n) => self.month_name(n, language, out),
            Field::Day(n @ 1..=2) => two(u64::from(self.day), n, out),
            Field::Day(n) => self.day_name(n == 3, language, out),
            Field::Weekday(n) => {
                let (prefix, names, suffix) = match (language, n) {
                    (Language::Japanese, 3) => ("", JAPANESE_DAYS, ""),
                    (Language::Japanese, _) => ("", JAPANESE_DAYS, "曜日"),
                    (Language::Chinese, 3) => ("周", CHINESE_DAYS, ""),
                    (Language::Taiwanese, 3) => ("週", CHINESE_DAYS, ""),
                    (_, 3) => ("", CHINESE_DAYS, ""),
                    _ => ("星期", CHINESE_DAYS, ""),
                };
                out.push_str(prefix);
                out.push_str(names[self.weekday]);
                out.push_str(suffix);
            }
            Field::Hour(n) => {
                let hour = if halves {
                    (self.hour() + 11) % 12 + 1
                } else {
                    self.hour()
                };
                two(hour, n, out);
            }
            Field::Minute(n) => two(self.seconds() / 60 % 60, n, out),
            Field::Second(n) => two(self.seconds() % 60, n, out),
            Field::Hours(n) => numerals.clock(days * 24 + self.hour(), n, out),
            Field::Minutes(n) => numerals.clock(days * 1440 + self.seconds() / 60, n, out),
            Field::Seconds(n) => numerals.clock(days * 86_400 + self.seconds(), n, out),
            Field::Fraction(n) => {
                let part = self.parts % 10u64.pow(self.places);
                let shown = part / 10u64.pow(self.places.saturating_sub(n as u32));
                out.push('.');
                numerals.digits(shown, n, out);
            }
            Field::Half(half) => out.push_str(&self.half(half, language)),
            // As Windows writes them in China.
            Field::SystemDate => {
                out.push_str(&format!("{}年{}月{}日", self.year, self.month, self.day));
            }
            Field::SystemTime => {
                let seconds = self.seconds();
                out.push_str(&format!(
                    "{}:{:02}:{:02}",
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60
                ));
            }
        }
    }

    fn month_name(&self, n: usize, language: Language, out: &mut String) {
        let at = self.month.clamp(1, 12) as usize - 1;
        let name = MONTHS[at];
        match (language, n) {
            (Language::Unsaid | Language::English, 3) => out.push_str(&name[..3]),
            (Language::Unsaid | Language::English, 5) => out.push_str(&name[..1]),
            (Language::Unsaid | Language::English, _) => out.push_str(name),
            (Language::Japanese, 3 | 5) => out.push_str(&self.month.to_string()),
            (Language::Chinese | Language::Taiwanese, 4 | 6..) => {
                out.push_str(CHINESE_MONTHS[at]);
            }
            (Language::Chinese | Language::Taiwanese, 5) => {
                out.extend(CHINESE_MONTHS[at].chars().next());
            }
            _ => out.push_str(&format!("{}月", self.month)),
        }
    }

    fn day_name(&self, short: bool, language: Language, out: &mut String) {
        let (prefix, name) = match (language, short) {
            (Language::Unsaid | Language::English, true) => ("", &DAYS[self.weekday][..3]),
            (Language::Unsaid | Language::English, false) => ("", DAYS[self.weekday]),
            (Language::Japanese, true) => ("", JAPANESE_DAYS[self.weekday]),
            (Language::Japanese, false) => {
                out.push_str(JAPANESE_DAYS[self.weekday]);
                ("", "曜日")
            }
            (Language::Chinese, true) => ("周", CHINESE_DAYS[self.weekday]),
            (Language::Taiwanese, true) => ("週", CHINESE_DAYS[self.weekday]),
            (_, false) => ("星期", CHINESE_DAYS[self.weekday]),
        };
        out.push_str(prefix);
        out.push_str(name);
    }

    fn half(&self, half: Half, language: Language) -> String {
        let morning = self.hour() < 12;
        let pick = |am: &str, pm: &str| if morning { am } else { pm }.to_owned();
        match (half, language) {
            (Half::Short(a, p), _) => if morning { a } else { p }.into(),
            (Half::Chinese, _) | (Half::Long, Language::Chinese | Language::Taiwanese) => {
                pick("上午", "下午")
            }
            (Half::Long, Language::Japanese) => pick("午前", "午後"),
            (Half::Long, _) => pick("AM", "PM"),
        }
    }

    /// The names of the era, for `g`, `gg` and `ggg`, and its year.
    fn era(&self, language: Language) -> Option<([&'static str; 3], u64)> {
        match language {
            Language::Japanese => {
                let (_, name, letter, first) =
                    ERAS.iter().find(|(from, ..)| self.serial_day >= *from)?;
                let short = name.chars().next().map_or(0, char::len_utf8);
                Some((
                    [*letter, &name[..short], *name],
                    (self.year - first + 1) as u64,
                ))
            }
            // The years of the Republic, from 1912.
            Language::Taiwanese if self.year > 1911 => {
                Some((["民國", "民國", "中華民國"], (self.year - 1911) as u64))
            }
            _ => None,
        }
    }
}
