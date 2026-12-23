//! R-06, R-07 and R-09 of specs/profile-tdee.md: the measured expenditure and the weight over time.

use jiff::civil::Date;
use jiff::{SignedDuration, ToSpan, ZonedDateTime, tz::TimeZone};

use crate::body::known_activity_factor;
use crate::format::Lang;
use crate::i18n::{fill, fill_count};
use crate::nutrition::{Meal, week_total};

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

fn hours(from: &ZonedDateTime, to: &ZonedDateTime) -> f64 {
    go_hours(to.timestamp().as_nanosecond() - from.timestamp().as_nanosecond())
}

/// Go's `Duration.Hours()`.
fn go_hours(nanoseconds: i128) -> f64 {
    const HOUR: i128 = 3_600_000_000_000;
    (nanoseconds / HOUR) as f64 + (nanoseconds % HOUR) as f64 / HOUR as f64
}

/// The weeks a report looks at.
pub const REPORT_WEEKS: usize = 12;

#[derive(Clone, Debug)]
pub struct Report {
    /// 0 without a week to measure on.
    pub estimated: f64,
    /// In percent.
    pub confidence: u8,
    /// From the profile; 0 without a metabolic rate.
    pub by_formula: f64,
    /// The weeks with meals, by their Monday, oldest first.
    pub weeks: Vec<(Date, Week)>,
    /// The estimate less the goal; 0 without one of them.
    pub over_target: f64,
}

/// `weeks` are the plans by their Monday, oldest first. The weight goes from Monday to Sunday: 6 days
/// against 7 of meals (DV-12).
pub fn report<'a>(
    weeks: impl IntoIterator<Item = (Date, &'a [Vec<Meal>; 7])>,
    weigh_ins: &[WeighIn],
    bmr: Option<f64>,
    activity: Option<&str>,
    target_kcal: Option<f64>,
) -> Report {
    let weight = |day: Date| {
        let at = day.to_zoned_datetime(TimeZone::UTC);
        at.map_or(0.0, |at| interpolate_weight(weigh_ins, &at))
    };
    let week = |(monday, days): (Date, &[Vec<Meal>; 7])| {
        let kcal = week_total(days).kcal;
        let logged = days_logged(days);
        let week = Week {
            avg_kcal: kcal / logged as f64,
            start_weight: weight(monday),
            end_weight: weight(monday.saturating_add(6.days())),
        };
        (logged > 0 && kcal != 0.0).then_some((monday, week))
    };
    let weeks: Vec<_> = weeks.into_iter().filter_map(week).collect();
    let history: Vec<_> = weeks.iter().map(|(_, w)| *w).collect();
    let (estimated, confidence) = estimate_from_history(&history);
    let bmr = bmr.filter(|b| *b > 0.0);
    let factor = activity.and_then(known_activity_factor).unwrap_or(1.2);
    let target = target_kcal.filter(|t| *t > 0.0 && estimated > 0.0);
    Report {
        estimated,
        confidence,
        by_formula: bmr.map_or(0.0, |b| b * factor),
        weeks,
        over_target: target.map_or(0.0, |t| estimated - t),
    }
}

/// The days with a meal; a reminder is not food.
pub fn days_logged(days: &[Vec<Meal>; 7]) -> usize {
    let logged = |d: &&Vec<Meal>| d.iter().any(|m| !m.is_reminder);
    days.iter().filter(logged).count()
}

/// The estimate a user takes as the goal: a plausible one, rounded.
pub fn accepted_target(estimate: f64) -> Option<f64> {
    (500.0..=8000.0)
        .contains(&estimate)
        .then(|| estimate.round())
}

/// How the weight changed in `span`: "−1,6 kg in 2 settimane".
pub fn weight_trend(lang: Lang, change_kg: f64, span: SignedDuration) -> String {
    if change_kg.abs() < 0.05 {
        return fill(lang, "stats.trend.steady", &[]);
    }
    let sign = if change_kg < 0.0 { '−' } else { '+' };
    let change = format!("{sign}{} kg", lang.dec(change_kg.abs(), 1));
    let days = (go_hours(span.as_nanos()) / 24.0).round() as i64;
    let args = [("Delta", &*change)];
    match days {
        ..2 => change,
        2..14 => fill_count(lang, "stats.trend.days", days, &args),
        _ => {
            let weeks = (days as f64 / 7.0).round() as i64;
            fill_count(lang, "stats.trend.weeks", weeks, &args)
        }
    }
}
