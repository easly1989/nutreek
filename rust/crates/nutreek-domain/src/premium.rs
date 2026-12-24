//! R-20 and R-21 of specs/premium-coach.md: who may use what.

use jiff::{SignedDuration, Timestamp, civil::Date, tz::TimeZone};

use crate::text::same_fold;

/// The database did not answer. Nobody has the feature then (OQ-19, DV-31).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable;

/// A feature as the administrator set it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feature {
    pub enabled: bool,
    pub premium: bool,
}

/// `feature` is `None` for a key that is not in the list, `active` the user's subscription, `None`
/// without a user.
pub fn has_feature(
    premium_enabled: bool,
    is_owner: bool,
    feature: Result<Option<Feature>, Unreadable>,
    active: Option<Result<bool, Unreadable>>,
) -> bool {
    if !premium_enabled || is_owner {
        return true;
    }
    match feature {
        Err(Unreadable) => false,
        Ok(None) => true,
        Ok(Some(f)) if !f.enabled => false,
        Ok(Some(f)) if !f.premium => true,
        Ok(Some(_)) => active.is_some_and(|a| a.unwrap_or(false)),
    }
}

/// The owner of the instance, by address (`NUTREEK_OWNER_EMAIL`); nobody when it is not set.
pub fn is_owner(email: &str, owner: &str) -> bool {
    !owner.is_empty() && same_fold(email.trim(), owner)
}

/// A subscription is over at the instant it expires.
pub fn is_active(status: &str, expires: Option<Timestamp>, now: Timestamp) -> bool {
    status == "active" && expires.is_none_or(|at| at > now)
}

/// The end of the last day of a subscription, as the administrator's form gives it.
pub fn expiry(last_day: Date) -> Result<Timestamp, jiff::Error> {
    let start = TimeZone::UTC.to_timestamp(last_day.at(0, 0, 0, 0))?;
    start.checked_add(SignedDuration::from_secs(24 * 3600 - 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_that_does_not_answer_closes() {
        let premium = Feature {
            enabled: true,
            premium: true,
        };
        let has = |feature, active| has_feature(true, false, feature, active);
        assert!(has(Ok(Some(premium)), Some(Ok(true))));
        assert!(!has(Ok(Some(premium)), Some(Err(Unreadable))));
        assert!(!has(Err(Unreadable), Some(Ok(true))));
        // Those who need no answer.
        assert!(has_feature(false, false, Err(Unreadable), None));
        assert!(has_feature(true, true, Err(Unreadable), None));
    }

    #[test]
    fn the_last_day_counts() {
        let end = expiry(Date::constant(2026, 12, 23)).unwrap();
        assert_eq!(end.to_string(), "2026-12-23T23:59:59Z");
        let second = SignedDuration::from_secs(1);
        assert!(
            is_active("active", Some(end), end - second) && !is_active("active", Some(end), end)
        );
    }
}
