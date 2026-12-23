//! R-09 and R-10 of specs/profile-tdee.md: the adaptive estimate and the weight between weigh-ins.

use jiff::ZonedDateTime;

const KCAL_PER_KG: f64 = 7700.0;

/// A week of the history; 0 is not known.
#[derive(Clone, Copy, Debug)]
pub struct Week {
    pub avg_kcal: f64,
    pub start_weight: f64,
    pub end_weight: f64,
}

/// The daily expenditure of one week, 0 without enough data.
pub fn estimate(w: Week) -> f64 {
    if w.avg_kcal == 0.0 || w.start_weight == 0.0 || w.end_weight == 0.0 {
        return 0.0;
    }
    (w.avg_kcal * 7.0 - (w.end_weight - w.start_weight) * KCAL_PER_KG) / 7.0
}

/// The mean of the plausible weeks, oldest first, the recent ones weighing more; and the
/// confidence in percent.
pub fn estimate_from_history(weeks: &[Week]) -> (f64, u8) {
    let (mut sum, mut total, mut n) = (0.0, 0.0, 0_u32);
    for t in weeks.iter().map(|w| estimate(*w)) {
        if t > 500.0 && t < 8000.0 {
            n += 1;
            sum += t * f64::from(n);
            total += f64::from(n);
        }
    }
    if n == 0 {
        return (0.0, 0);
    }
    (sum / total, (n.min(4) * 25) as u8)
}

#[derive(Clone, Debug)]
pub struct WeighIn {
    pub at: ZonedDateTime,
    pub kg: f64,
}

/// The weight at `at`: the one of that calendar day, else on the line between the neighbours, else
/// the nearest; 0 without any.
pub fn interpolate_weight(logs: &[WeighIn], at: &ZonedDateTime) -> f64 {
    if let Some(l) = logs.iter().find(|l| l.at.date() == at.date()) {
        return l.kg;
    }
    // Of two at the same moment the first counts.
    let (mut before, mut after): (Option<&WeighIn>, Option<&WeighIn>) = (None, None);
    for l in logs {
        if l.at < *at {
            if before.is_none_or(|b| l.at > b.at) {
                before = Some(l);
            }
        } else if after.is_none_or(|a| l.at < a.at) {
            after = Some(l);
        }
    }
    let (Some(before), Some(after)) = (before, after) else {
        return before.or(after).map_or(0.0, |l| l.kg);
    };
    let fraction = hours(&before.at, at) / hours(&before.at, &after.at);
    before.kg + fraction * (after.kg - before.kg)
}

/// Go's `Duration.Hours()`.
fn hours(from: &ZonedDateTime, to: &ZonedDateTime) -> f64 {
    const HOUR: i128 = 3_600_000_000_000;
    let d = to.timestamp().as_nanosecond() - from.timestamp().as_nanosecond();
    (d / HOUR) as f64 + (d % HOUR) as f64 / HOUR as f64
}
