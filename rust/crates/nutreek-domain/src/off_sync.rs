//! R-30 of specs/integrations.md: the local copy of OpenFoodFacts. A bootstrap reads the whole
//! export, the deltas the changes of a day.

use std::sync::LazyLock;

use jiff::{SignedDuration, Timestamp};
use regex::Regex;

/// Changes when the parser reads something new: the next synchronisation is then a bootstrap.
pub const PARSER_VERSION: i64 = 2;

/// The deltas never say what OpenFoodFacts deleted: a bootstrap this old is made again.
const BOOTSTRAP_MAX_AGE: SignedDuration = SignedDuration::from_hours(30 * 24);

/// A file of the products changed between two moments, in Unix seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delta {
    pub name: String,
    pub from: i64,
    pub to: i64,
}

impl Delta {
    pub fn parse(name: &str) -> Option<Self> {
        static NAME: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^openfoodfacts_products_([0-9]+)_([0-9]+)\.json\.gz$").unwrap()
        });
        let parts = NAME.captures(name)?;
        let (from, to) = (parts[1].parse().ok()?, parts[2].parse().ok()?);
        (from < to).then(|| Self {
            name: name.to_owned(),
            from,
            to,
        })
    }
}

/// The files that an `index.txt` names, one for each line.
pub fn index(text: &str) -> Vec<Delta> {
    text.lines()
        .filter_map(|line| Delta::parse(line.trim()))
        .collect()
}

/// The deltas that end after `high_water`, oldest first. `None` when they leave a hole: only a
/// bootstrap has what changed in it.
pub fn pending(index: &[Delta], high_water: i64) -> Option<Vec<Delta>> {
    let mut index: Vec<_> = index.iter().collect();
    index.sort_by_key(|d| d.from);
    let mut reached = high_water;
    let mut out = Vec::new();
    for d in index {
        if d.to <= reached {
            continue;
        }
        if d.from > reached {
            return None;
        }
        reached = d.to;
        out.push(d.clone());
    }
    Some(out)
}

/// The deltas after a bootstrap. When the export is older than all of them another bootstrap would
/// not help: they are taken from the oldest, and `true` says that something is missing.
pub fn pending_after_bootstrap(index: &[Delta], high_water: i64) -> (Vec<Delta>, bool) {
    if let Some(deltas) = pending(index, high_water) {
        return (deltas, false);
    }
    let oldest = index.iter().map(|d| d.from).min().unwrap_or(0);
    (pending(index, oldest).unwrap_or_default(), true)
}

/// What is stored about the local copy.
#[derive(Clone, Copy, Debug, Default)]
pub struct State {
    pub last_synced: Option<Timestamp>,
    pub last_bootstrap: Option<Timestamp>,
    /// The copy is up to date to here.
    pub high_water: Option<Timestamp>,
    pub parser_version: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Forced,
    NeverDone,
    NewParser,
    TooOld,
}

/// Why the next synchronisation must be a bootstrap; `None` when the deltas may be enough.
pub fn bootstrap_reason(state: &State, forced: bool, now: Timestamp) -> Option<Reason> {
    let too_old = |at| now.duration_since(at) > BOOTSTRAP_MAX_AGE;
    if forced {
        Some(Reason::Forced)
    } else if state.high_water.is_none() {
        Some(Reason::NeverDone)
    } else if state.parser_version != PARSER_VERSION {
        Some(Reason::NewParser)
    } else {
        let old = state.last_bootstrap.is_none_or(too_old);
        old.then_some(Reason::TooOld)
    }
}

/// The scheduler looks every hour and starts when the last success is `interval` old.
pub fn is_due(state: &State, interval: SignedDuration, now: Timestamp) -> bool {
    let recent = |at| now.duration_since(at) < interval;
    !state.last_synced.is_some_and(recent) || state.parser_version != PARSER_VERSION
}

/// What a bootstrap read, before it replaces the copy in use.
#[derive(Clone, Copy, Debug)]
pub struct Export {
    pub rows: u64,
    pub malformed: u64,
    /// The products kept.
    pub products: u64,
    /// The latest change of any product, in Unix seconds.
    pub newest: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    Malformed,
    Empty,
    /// Far fewer products than the copy in use.
    TooFew,
}

impl Export {
    /// A broken export must not empty the copy of `current` products. Gives how far the new one
    /// reaches: never past `now`, or a product dated in the future would hold back the deltas.
    pub fn check(&self, current: u64, now: i64) -> Result<i64, Broken> {
        if self.malformed * 100 > self.rows {
            return Err(Broken::Malformed);
        }
        if self.products == 0 || self.newest == 0 {
            return Err(Broken::Empty);
        }
        if current > 1000 && self.products * 100 < current * 80 {
            return Err(Broken::TooFew);
        }
        Ok(self.newest.min(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_export_is_refused() {
        let good = Export {
            rows: 10_000,
            malformed: 100,
            products: 800,
            newest: 50,
        };
        assert_eq!(
            (good.check(1000, 60), good.check(1000, 40)),
            (Ok(50), Ok(40))
        );
        assert_eq!(good.check(1001, 60), Err(Broken::TooFew));
        let more = Export {
            products: 1600,
            ..good
        };
        assert_eq!(
            (more.check(2000, 60), more.check(2001, 60)),
            (Ok(50), Err(Broken::TooFew))
        );
        let malformed = Export {
            malformed: 101,
            ..good
        };
        assert_eq!(malformed.check(0, 60), Err(Broken::Malformed));
        let empty = Export {
            products: 0,
            ..good
        };
        assert_eq!(empty.check(0, 60), Err(Broken::Empty));
        let undated = Export { newest: 0, ..good };
        assert_eq!(undated.check(0, 60), Err(Broken::Empty));
    }

    #[test]
    fn the_scheduler_waits_for_the_interval() {
        let day = SignedDuration::from_hours(24);
        let now: Timestamp = "2026-03-01T12:00:00Z".parse().unwrap();
        let state = |age, parser_version| State {
            last_synced: Some(now - age),
            parser_version,
            ..State::default()
        };
        let almost = day - SignedDuration::from_secs(1);
        assert!(is_due(&State::default(), day, now));
        assert!(is_due(&state(day, PARSER_VERSION), day, now));
        assert!(!is_due(&state(almost, PARSER_VERSION), day, now));
        assert!(is_due(&state(SignedDuration::ZERO, 1), day, now));
    }
}
