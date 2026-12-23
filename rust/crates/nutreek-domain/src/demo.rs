//! R-37 of specs/integrations.md: how long a demo lasts.

use jiff::{SignedDuration, Timestamp, ToSpan, civil::Time, tz::TimeZone};

/// Every demo is deleted at this time, UTC.
const PURGE: Time = Time::constant(3, 0, 0, 0);

/// The use of a demo is written down at most this often.
pub const SEEN_EVERY: SignedDuration = SignedDuration::from_mins(1);

/// The addresses of the demo's users end with it.
const EMAIL_DOMAIN: &str = "@demo.invalid";

/// The next nightly deletion, after `now`.
pub fn next_nightly(now: Timestamp) -> Result<Timestamp, jiff::Error> {
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    let tonight = TimeZone::UTC.to_timestamp(today.to_datetime(PURGE))?;
    if tonight > now {
        return Ok(tonight);
    }
    tonight.checked_add(24.hours())
}

/// A demo last used before this moment is deleted.
pub fn idle_since(now: Timestamp, idle: SignedDuration) -> Result<Timestamp, jiff::Error> {
    now.checked_sub(idle)?.checked_sub(SEEN_EVERY)
}

/// How long a demo lasts without use, in hours rounded up, for the notices.
pub fn idle_hours(idle: SignedDuration) -> i64 {
    let hours = idle.as_hours();
    hours + i64::from(idle > SignedDuration::from_hours(hours))
}

/// A limit of the configuration: a whole number above zero.
pub fn limit(text: &str) -> Option<i64> {
    text.parse().ok().filter(|n| *n > 0)
}

/// The demo deletes its users, so it refuses a database with one it did not make. The comparison
/// ignores the case, as SQLite's `LIKE` does.
pub fn is_demo_user(email: &str) -> bool {
    let start = email.len().checked_sub(EMAIL_DOMAIN.len());
    let end = start.and_then(|at| email.get(at..));
    end.is_some_and(|end| end.eq_ignore_ascii_case(EMAIL_DOMAIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_users() {
        assert_eq!(
            (limit("200"), limit("0"), limit("-1"), limit("a")),
            (Some(200), None, None, None)
        );
        assert!(is_demo_user("x@DEMO.invalid") && !is_demo_user("x@example.test"));
        assert_eq!(idle_hours(SignedDuration::from_mins(120)), 2);
        assert_eq!(idle_hours(SignedDuration::from_mins(121)), 3);
        let now: Timestamp = "2026-03-01T12:00:00Z".parse().unwrap();
        let since = idle_since(now, SignedDuration::from_hours(2)).unwrap();
        assert_eq!(since.to_string(), "2026-03-01T09:59:00Z");
    }
}
