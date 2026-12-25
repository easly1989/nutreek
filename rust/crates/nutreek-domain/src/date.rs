//! Days, weeks and stored times (specs/formats.md, section 6).

use jiff::civil::{Date, DateTime, Time};
use jiff::{Timestamp, ToSpan, tz::TimeZone};

use crate::format::Lang;
use crate::i18n::{fill, t};

const WEEKDAYS: [&str; 7] = [
    "format.weekday.monday",
    "format.weekday.tuesday",
    "format.weekday.wednesday",
    "format.weekday.thursday",
    "format.weekday.friday",
    "format.weekday.saturday",
    "format.weekday.sunday",
];

const MONTHS: [&str; 12] = [
    "format.month.january",
    "format.month.february",
    "format.month.march",
    "format.month.april",
    "format.month.may",
    "format.month.june",
    "format.month.july",
    "format.month.august",
    "format.month.september",
    "format.month.october",
    "format.month.november",
    "format.month.december",
];

/// A date written exactly as YYYY-MM-DD: addresses, forms and the API.
pub fn parse_day(text: &str) -> Option<Date> {
    let day: Date = text.parse().ok()?;
    (text.len() == 10 && day.to_string() == text).then_some(day)
}

/// A day of the database, which may have a time after it: `2026-11-04T00:00:00Z`.
pub fn stored_day(text: &str) -> Option<Date> {
    parse_day(text.split('T').next()?)
}

/// A time of the database: what SQLite writes (`2026-12-31 23:59:59`, UTC), RFC 3339, or the text
/// of a Go `time.Time` (`2026-12-31 23:59:59.5 +0100 CET m=+0.1`).
pub fn stored_time(text: &str) -> Option<Timestamp> {
    let text = text.split("m=").next()?.trim();
    let words: Vec<&str> = text.split(' ').collect();
    if let [day, time, offset, zone] = words[..] {
        // As in Go, a zone without a name is its offset, in whole hours.
        let named = zone.starts_with(|c: char| c.is_ascii_uppercase()) || zone.len() == 3;
        return format!("{day}T{time}{offset}")
            .parse()
            .ok()
            .filter(|_| named);
    }
    text.parse().ok().or_else(|| {
        let utc: DateTime = text.parse().ok()?;
        TimeZone::UTC.to_timestamp(utc).ok()
    })
}

/// A time of day typed as `HH:MM`, or `H:MM`.
pub fn parse_clock(text: &str) -> Option<Time> {
    let (hour, minute) = text.split_once(':')?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if !matches!(hour.len(), 1..=2) || minute.len() != 2 || !digits(hour) || !digits(minute) {
        return None;
    }
    Time::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()
}

/// The Monday of the week of `day`.
pub fn monday_of(day: Date) -> Date {
    day.saturating_sub(day.weekday().to_monday_zero_offset().days())
}

/// "Lunedì".
pub fn weekday(lang: Lang, day: Date) -> String {
    day_name(lang, day.weekday().to_monday_zero_offset().into())
}

/// The name of a day of a plan: 0 is Monday, -1 every day.
pub fn day_name(lang: Lang, day: i64) -> String {
    if day == -1 {
        return t(lang, "format.every_day");
    }
    let key = usize::try_from(day).ok().and_then(|d| WEEKDAYS.get(d));
    key.map_or_else(|| "?".to_owned(), |key| t(lang, key))
}

/// `day_name` in short, "Lun"; "every day" stays whole.
pub fn day_label(lang: Lang, day: i64) -> String {
    let name = day_name(lang, day);
    if day == -1 { name } else { prefix(&name, 3) }
}

/// The first `n` letters: the short forms of days and months.
pub fn prefix(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// "ottobre".
pub fn month(lang: Lang, day: Date) -> String {
    let i = usize::from(day.month().unsigned_abs()) - 1;
    MONTHS.get(i).map(|key| t(lang, key)).unwrap_or_default()
}

/// "12 ott", "Oct 12".
pub fn short_date(lang: Lang, day: Date) -> String {
    let month = prefix(&month(lang, day), 3);
    let args = [("Day", &*day.day().to_string()), ("Month", &month)];
    fill(lang, "format.short_date", &args)
}

/// The days from Monday `start` to the last Sunday of `weeks` weeks: "12–18 ottobre".
pub fn weeks_range(lang: Lang, start: Date, weeks: i64) -> String {
    let weeks = weeks.clamp(1, 1000);
    let end = start.saturating_add((7 * weeks - 1).days());
    let key = if start.year() != end.year() {
        "format.range.cross_year"
    } else if start.month() != end.month() {
        "format.range.cross_month"
    } else {
        "format.range.same_month"
    };
    fill(
        lang,
        key,
        &[
            ("StartDay", &start.day().to_string()),
            ("StartMonth", &month(lang, start)),
            ("StartYear", &start.year().to_string()),
            ("EndDay", &end.day().to_string()),
            ("EndMonth", &month(lang, end)),
            ("EndYear", &end.year().to_string()),
        ],
    )
}
