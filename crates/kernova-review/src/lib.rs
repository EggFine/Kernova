//! When something was done, and by whom, as comments and tracked changes
//! say it, and comments in plain text.
//!
//! The comments of a document are its own: they are written in text with a
//! format. Those of workbooks and presentations are [`Comment`]s.

mod comment;

pub use comment::{Comment, CommentChange, CommentId, InvalidCommentId, Thread, threads};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

/// Someone's name, as it stands beside what they did. The same name is on
/// many changes, so copies share it.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Author(Arc<str>);

impl Author {
    pub fn new(name: impl Into<Arc<str>>) -> Self {
        Author(name.into())
    }

    pub fn name(&self) -> &str {
        &self.0
    }

    /// The first letters of the words of the name, or its last two
    /// characters if it is in Chinese, as Office makes them for a card
    /// that shows no picture.
    pub fn initials(&self) -> String {
        let name = self.0.trim();
        let is_chinese = |c: char| matches!(u32::from(c), 0x2E80..=0x9FFF | 0xF900..=0xFAFF);
        if name.chars().any(is_chinese) {
            let chars: Vec<char> = name.chars().filter(|c| !c.is_whitespace()).collect();
            return chars[chars.len().saturating_sub(2)..].iter().collect();
        }
        let words = name.split(|c: char| c.is_whitespace() || matches!(c, '-' | '_' | '.'));
        let firsts: Vec<char> = words.filter_map(|word| word.chars().next()).collect();
        let shown: Vec<char> = match firsts[..] {
            [] => return String::new(),
            [only] => vec![only],
            [first, .., last] => vec![first, last],
        };
        shown.into_iter().flat_map(char::to_uppercase).collect()
    }
}

impl Default for Author {
    fn default() -> Self {
        Author::new("")
    }
}

impl From<&str> for Author {
    fn from(name: &str) -> Self {
        Author::new(name)
    }
}

impl fmt::Debug for Author {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for Author {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for Author {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Author {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Author::new(String::deserialize(deserializer)?))
    }
}

/// A moment, as the clock on the wall showed it where it was, to the second.
///
/// That is what Word files hold. How far that clock was from universal time
/// is known of what newer versions of Word, and Kernova, wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Moment {
    /// Seconds since 1970 began by that clock.
    clock: i64,
    /// Minutes that clock was ahead of universal time.
    offset: Option<i16>,
}

const DAY: i64 = 24 * 60 * 60;

impl Moment {
    /// The moment `seconds` after 1970 began in universal time, where clocks
    /// are `offset` minutes ahead of it.
    pub fn new(seconds: i64, offset: i16) -> Self {
        Moment {
            clock: seconds + i64::from(offset) * 60,
            offset: Some(offset),
        }
    }

    /// What a clock showed, wherever that was.
    pub fn from_clock(date: (i64, u8, u8), time: (u8, u8, u8)) -> Option<Self> {
        let ((year, month, day), (hour, minute, second)) = (date, time);
        let fits = (1..=12).contains(&month)
            && (1..=days_in(year, month)).contains(&day)
            && (hour < 24 && minute < 60 && second < 61);
        fits.then(|| Moment {
            clock: days_from(year, month, day) * DAY
                + i64::from(hour) * 3600
                + i64::from(minute) * 60
                + i64::from(second.min(59)),
            offset: None,
        })
    }

    /// The same moment with what universal time was then: the nearest
    /// quarter of an hour, as the clocks of the world differ.
    pub fn with_universal(self, universal: Moment) -> Self {
        let minutes = (self.clock - universal.clock) as f64 / 60.0;
        let offset = (minutes / 15.0).round() * 15.0;
        let sane = offset.abs() <= 14.0 * 60.0;
        Moment {
            offset: sane.then_some(offset as i16),
            ..self
        }
    }

    /// The year, month and day the clock was at.
    pub fn date(&self) -> (i64, u8, u8) {
        date_of(self.clock.div_euclid(DAY))
    }

    /// The hour, minute and second.
    pub fn time(&self) -> (u8, u8, u8) {
        let seconds = self.clock.rem_euclid(DAY);
        let part = |value: i64| value as u8;
        (
            part(seconds / 3600),
            part(seconds / 60 % 60),
            part(seconds % 60),
        )
    }

    /// The moment in universal time, if that is known.
    pub fn universal(&self) -> Option<Moment> {
        self.offset.map(|offset| Moment {
            clock: self.clock - i64::from(offset) * 60,
            offset: Some(0),
        })
    }

    /// Seconds from this moment to another: by universal time if it is known
    /// of both, else by their clocks.
    pub fn until(&self, other: Moment) -> i64 {
        match (self.universal(), other.universal()) {
            (Some(from), Some(to)) => to.clock - from.clock,
            _ => other.clock - self.clock,
        }
    }

    /// What the clock showed, as `2026-12-22T09:30:00`.
    pub fn clock_text(&self) -> String {
        let ((year, month, day), (hour, minute, second)) = (self.date(), self.time());
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
    }
}

/// `2026-12-22T09:30:00+08:00`, or without the end where that is not known.
impl fmt::Display for Moment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.clock_text())?;
        let Some(offset) = self.offset else {
            return Ok(());
        };
        let sign = if offset < 0 { '-' } else { '+' };
        let minutes = offset.unsigned_abs();
        write!(f, "{sign}{:02}:{:02}", minutes / 60, minutes % 60)
    }
}

/// Reads what [`Moment`] shows, a date alone, `Z` for universal time, and
/// parts of a second, which are dropped.
impl FromStr for Moment {
    type Err = InvalidMoment;

    fn from_str(text: &str) -> Result<Self, InvalidMoment> {
        let text = text.trim();
        let (date, rest) = text.split_once(['T', ' ']).unwrap_or((text, "00:00:00"));
        let zone = rest.find(['Z', 'z', '+', '-']).unwrap_or(rest.len());
        let (time, zone) = rest.split_at(zone);
        let mut date = date.split('-').map(str::parse::<u32>);
        let mut next = || date.next().and_then(Result::ok).ok_or(InvalidMoment);
        let (year, month, day) = (next()?, next()?, next()?);
        let mut time = time.split(':');
        let mut next = |missing: Option<u8>| match time.next() {
            Some(part) => part.split('.').next().unwrap_or(part).parse().ok(),
            None => missing,
        };
        let hour = next(None).ok_or(InvalidMoment)?;
        let minute = next(None).ok_or(InvalidMoment)?;
        let second = next(Some(0)).ok_or(InvalidMoment)?;
        let narrow = |value: u32| u8::try_from(value).map_err(|_| InvalidMoment);
        let date = (i64::from(year), narrow(month)?, narrow(day)?);
        let moment = Moment::from_clock(date, (hour, minute, second)).ok_or(InvalidMoment)?;
        let offset = match zone {
            "" => None,
            "Z" | "z" => Some(0),
            _ => {
                let (sign, clock) = zone.split_at(1);
                let (hours, minutes) = clock.split_once(':').unwrap_or((clock, "0"));
                let part = |text: &str| text.parse::<u8>().map_err(|_| InvalidMoment);
                let (hours, minutes) = (part(hours)?, part(minutes)?);
                if hours > 14 || minutes > 59 {
                    return Err(InvalidMoment);
                }
                let ahead = i16::from(hours) * 60 + i16::from(minutes);
                Some(if sign == "-" { -ahead } else { ahead })
            }
        };
        Ok(Moment { offset, ..moment })
    }
}

/// Text that says no moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidMoment;

impl fmt::Display for InvalidMoment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a date and time")
    }
}

impl std::error::Error for InvalidMoment {}

impl Serialize for Moment {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Moment {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(D::Error::custom)
    }
}

/// Who did something, and when.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Stamp {
    pub author: Author,
    /// Not every file says when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Moment>,
}

impl Stamp {
    pub fn new(author: impl Into<Author>, at: Moment) -> Self {
        Stamp {
            author: author.into(),
            at: Some(at),
        }
    }

    /// The same without seconds, as Word dates tracked changes, so that what
    /// someone types in one go has one date.
    pub fn to_the_minute(self) -> Self {
        Stamp {
            at: self.at.map(|at| Moment {
                clock: at.clock - at.clock.rem_euclid(60),
                ..at
            }),
            ..self
        }
    }
}

/// Days from the start of 1970 to a day, in the calendar used today. The
/// year is taken to start in March, so that a leap day ends it.
fn days_from(year: i64, month: u8, day: u8) -> i64 {
    let (month, day) = (i64::from(month), i64::from(day));
    let year = if month > 2 { year } else { year - 1 };
    let cycle = year.div_euclid(400);
    let of_cycle = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    cycle * 146_097 + of_cycle * 365 + of_cycle / 4 - of_cycle / 100 + of_year - 719_468
}

/// The day so many days after 1970 began.
fn date_of(days: i64) -> (i64, u8, u8) {
    let days = days + 719_468;
    let cycle = days.div_euclid(146_097);
    let of_cycle = days.rem_euclid(146_097);
    let year = (of_cycle - of_cycle / 1460 + of_cycle / 36_524 - of_cycle / 146_096) / 365;
    let of_year = of_cycle - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + cycle * 400 + i64::from(month <= 2);
    (year, month as u8, day as u8)
}

fn days_in(year: i64, month: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_written_and_read_back() {
        for text in [
            "2026-12-22T09:30:05+08:00",
            "1969-12-31T23:59:59-05:30",
            "2024-02-29T00:00:00",
            "2000-02-29T12:00:00+00:00",
        ] {
            let moment: Moment = text.parse().unwrap();
            assert_eq!(moment.to_string(), text);
            let json = serde_json::to_string(&moment).unwrap();
            assert_eq!(serde_json::from_str::<Moment>(&json).unwrap(), moment);
        }
        let universal: Moment = "2026-12-22T01:30:05.123Z".parse().unwrap();
        assert_eq!(universal, Moment::new(1_797_903_005, 0));
        assert_eq!("2026-12-22".parse::<Moment>().unwrap().time(), (0, 0, 0));
        for wrong in [
            "",
            "2025-02-29",
            "2026-13-01T00:00:00",
            "24:00",
            "2026-12-22T25:00",
        ] {
            assert!(wrong.parse::<Moment>().is_err(), "{wrong}");
        }
        // Every day of four hundred years is another, one after the last.
        for day in -146_097..146_097 {
            let (year, month, of_month) = date_of(day);
            assert_eq!(days_from(year, month, of_month), day);
        }
    }

    #[test]
    fn moments_are_apart_by_universal_time() {
        let here: Moment = "2026-12-22T09:30:00+08:00".parse().unwrap();
        let there: Moment = "2026-12-21T21:30:00-05:00".parse().unwrap();
        assert_eq!(here.until(there), 3600);
        assert_eq!(
            here.universal().unwrap().clock_text(),
            "2026-12-22T01:30:00"
        );
        // One of an older file, of which only the clock is known.
        let old: Moment = "2026-12-22T09:00:00".parse().unwrap();
        assert_eq!(old.until(here), 1800);
        let known = old.with_universal("2026-12-22T01:00:02Z".parse().unwrap());
        assert_eq!(known.to_string(), "2026-12-22T09:00:00+08:00");
    }

    #[test]
    fn initials_are_as_office_makes_them() {
        let initials = |name: &str| Author::from(name).initials();
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("Ada King Lovelace"), "AL");
        assert_eq!(initials("eggfine"), "E");
        assert_eq!(initials("王小明"), "小明");
        assert_eq!(initials("王"), "王");
        assert_eq!(initials("  "), "");
    }
}
