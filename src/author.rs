//! Who the person at this computer is, as comments and tracked changes say
//! it, and how long ago something was written.

use gpui_kit::App;
use jiff::{Timestamp, ToSpan as _, ZonedDateTime, tz::TimeZone};
use kernova_document::{Author, Comment, Moment, Stamp};
use serde::{Deserialize, Serialize};

/// The name comments and changes are signed with, as chosen in 设置.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AuthorPrefs {
    /// None for the name of the account at this computer.
    pub name: Option<String>,
    /// None for those the name gives.
    pub initials: Option<String>,
}

/// The name of the account at this computer.
pub(crate) fn account_name() -> String {
    let name = ["USERNAME", "USER", "LOGNAME"].into_iter();
    let mut names = name.filter_map(|variable| std::env::var(variable).ok());
    let name = names.find(|name| !name.trim().is_empty());
    name.unwrap_or_else(|| "作者".to_owned())
}

/// Who writes comments here.
pub(crate) fn me(cx: &App) -> Author {
    let chosen = crate::state::current(cx).author.name;
    Author::new(chosen.unwrap_or_else(account_name))
}

/// A comment by the person here, written now.
pub(crate) fn new_comment(cx: &App) -> Comment {
    let mut comment = Comment::new(Stamp::new(me(cx), now()));
    if let Some(initials) = crate::state::current(cx).author.initials {
        comment.initials = initials;
    }
    comment
}

/// The time by the clock here.
pub(crate) fn now() -> Moment {
    let now = ZonedDateTime::now();
    let offset = now.offset().seconds() / 60;
    Moment::new(now.timestamp().as_second(), offset as i16)
}

/// When something was written, as people say it, and to the minute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    pub short: String,
    pub full: String,
}

/// Says when something was written that `now` is after.
pub(crate) fn written(at: Moment, now: Moment) -> Written {
    let ago = at.until(now);
    let zone = TimeZone::system();
    let clock = |seconds_ago: i64| -> Option<ZonedDateTime> {
        let time = Timestamp::now().checked_sub(seconds_ago.seconds()).ok()?;
        Some(time.to_zoned_datetime(zone.clone()))
    };
    let (Some(then), Some(today)) = (clock(ago), clock(0)) else {
        let ((year, month, day), (hour, minute, _)) = (at.date(), at.time());
        let full = format!("{year}年{month}月{day}日 {hour:02}:{minute:02}");
        return Written {
            short: full.clone(),
            full,
        };
    };
    say(&then, &today, ago)
}

/// Says when something was written, for paper: to the minute.
pub(crate) fn written_on_paper(at: Moment) -> String {
    written(at, now()).full
}

fn say(then: &ZonedDateTime, today: &ZonedDateTime, ago: i64) -> Written {
    let clock = format!("{:02}:{:02}", then.hour(), then.minute());
    let day = format!("{}月{}日", then.month(), then.day());
    let full = format!("{}年{day} {clock}", then.year());
    let is_on = |date: Option<jiff::civil::Date>| date == Some(then.date());
    // A clock a little ahead of this one is no reason to say a date.
    let short = match ago {
        -60..60 => "刚刚".to_owned(),
        60..3600 => format!("{} 分钟前", ago / 60),
        _ if is_on(Some(today.date())) => format!("今天 {clock}"),
        _ if is_on(today.date().yesterday().ok()) => format!("昨天 {clock}"),
        _ if then.year() == today.year() => format!("{day} {clock}"),
        _ => format!("{}年{day}", then.year()),
    };
    Written { short, full }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_something_was_written_is_said_as_people_say_it() {
        let today: ZonedDateTime = "2026-12-22T14:30:00[Asia/Shanghai]".parse().unwrap();
        let short = |then: &str| {
            let then: ZonedDateTime = format!("{then}[Asia/Shanghai]").parse().unwrap();
            let ago = today.timestamp().as_second() - then.timestamp().as_second();
            say(&then, &today, ago).short
        };
        assert_eq!(short("2026-12-22T14:29:30"), "刚刚");
        assert_eq!(
            short("2026-12-22T14:30:20"),
            "刚刚",
            "another clock is ahead"
        );
        assert_eq!(short("2026-12-22T14:27:00"), "3 分钟前");
        assert_eq!(short("2026-12-22T09:05:00"), "今天 09:05");
        assert_eq!(short("2026-12-21T14:20:00"), "昨天 14:20");
        assert_eq!(short("2026-12-01T08:00:00"), "12月1日 08:00");
        assert_eq!(short("2025-03-01T08:00:00"), "2025年3月1日");
        let then: ZonedDateTime = "2025-03-01T08:00:00[Asia/Shanghai]".parse().unwrap();
        assert_eq!(say(&then, &today, 10_000_000).full, "2025年3月1日 08:00");
    }

    #[test]
    fn what_is_written_now_was_written_just_now() {
        assert_eq!(written(now(), now()).short, "刚刚");
    }
}
