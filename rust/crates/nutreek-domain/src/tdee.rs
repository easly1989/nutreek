//! R-06, R-07 and R-09 of specs/profile-tdee.md: the measured expenditure and the weight over time.

use jiff::civil::Date;
use jiff::{SignedDuration, ToSpan, ZonedDateTime, tz::TimeZone};

use crate::body::activity_factor;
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

/// `weeks` are the plans by their Monday, oldest first. A week counts once it is over (DV-55). Its
/// weight goes from its Monday to the next, as many days as its meals (DV-54), and is known only with
/// a weigh-in on the first or at most 7 days before, and one on the second or at most 7 days after
/// (DV-53).
pub fn report<'a>(
    weeks: impl IntoIterator<Item = (Date, &'a [Vec<Meal>; 7])>,
    weigh_ins: &[WeighIn],
    bmr: Option<f64>,
    activity: Option<&str>,
    target_kcal: Option<f64>,
    today: Date,
) -> Report {
    let weight = |day: Date| {
        let at = day.to_zoned_datetime(TimeZone::UTC);
        at.map_or(0.0, |at| interpolate_weight(weigh_ins, &at))
    };
    let week = |(monday, days): (Date, &[Vec<Meal>; 7])| {
        let kcal = week_total(days).kcal;
        let logged = days_logged(days);
        let next = monday.saturating_add(7.days());
        let weighed = |from: Date, to: Date| {
            let days = from..=to;
            weigh_ins.iter().any(|w| days.contains(&w.at.date()))
        };
        let bracketed = weighed(monday.saturating_sub(7.days()), monday)
            && weighed(next, next.saturating_add(7.days()));
        let measured = |day| if bracketed { weight(day) } else { 0.0 };
        let week = Week {
            avg_kcal: kcal / logged as f64,
            start_weight: measured(monday),
            end_weight: measured(next),
        };
        (next <= today && logged > 0 && kcal != 0.0).then_some((monday, week))
    };
    let weeks: Vec<_> = weeks.into_iter().filter_map(week).collect();
    let history: Vec<_> = weeks.iter().map(|(_, w)| *w).collect();
    let (estimated, confidence) = estimate_from_history(&history);
    let bmr = bmr.filter(|b| *b > 0.0);
    let factor = activity_factor(activity.unwrap_or_default());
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nutrition::{Food, Ingredient, Macros, MealItem, Unit};

    const MONDAY: Date = Date::constant(2026, 3, 2);

    /// One meal of 2000 kcal on each of the seven days.
    fn planned() -> [Vec<Meal>; 7] {
        let meal = Meal {
            id: 1,
            name: "Lunch".to_owned(),
            start_time: String::new(),
            end_time: String::new(),
            is_reminder: false,
            note: String::new(),
            items: vec![MealItem {
                id: 1,
                food: Food::Ingredient(Ingredient {
                    id: 1,
                    name: String::new(),
                    unit: Unit::Gram,
                    per_100: Macros {
                        kcal: 2000.0,
                        ..Macros::default()
                    },
                    unit_weight_g: None,
                }),
                quantity: 100.0,
                pieces: false,
                owner_skip: false,
            }],
            cheats: Vec::new(),
        };
        std::array::from_fn(|_| vec![meal.clone()])
    }

    /// The week of `MONDAY` with a weigh-in on each of these days after it, read `today` days after it.
    fn measured(weigh_ins: &[(i64, f64)], today: i64) -> Vec<(Date, Week)> {
        let day = |n: i64| MONDAY.saturating_add(n.days());
        let weigh_ins: Vec<_> = weigh_ins
            .iter()
            .map(|(n, kg)| WeighIn {
                at: day(*n).to_zoned_datetime(TimeZone::UTC).unwrap(),
                kg: *kg,
            })
            .collect();
        let days = planned();
        report([(MONDAY, &days)], &weigh_ins, None, None, None, day(today)).weeks
    }

    fn weights(weigh_ins: &[(i64, f64)]) -> (f64, f64) {
        let week = measured(weigh_ins, 30)[0].1;
        (week.start_weight, week.end_weight)
    }

    #[test]
    fn a_week_needs_weigh_ins_on_both_sides() {
        for one_side in [
            &[][..],
            &[(0, 80.0)],
            &[(-3, 80.0), (6, 79.0)],
            &[(1, 80.0), (9, 79.0)],
            // More than a week off a Monday.
            &[(-8, 80.0), (7, 79.0)],
            &[(0, 80.0), (15, 79.0)],
            &[(0, 80.0), (77, 70.0)],
        ] {
            assert_eq!(weights(one_side), (0.0, 0.0), "{one_side:?}");
        }
        assert_eq!(weights(&[(0, 80.0), (7, 79.0)]), (80.0, 79.0));
        assert_eq!(weights(&[(-7, 81.0), (14, 78.0)]), (80.0, 79.0));
    }

    #[test]
    fn the_report_weighs_the_later_week_more_and_compares_it_with_the_goal() {
        let day = |n: i64| MONDAY.saturating_add(n.days());
        let weigh_ins = [(0, 80.0), (7, 79.3), (14, 79.3)].map(|(n, kg)| WeighIn {
            at: day(n).to_zoned_datetime(TimeZone::UTC).unwrap(),
            kg,
        });
        let days = planned();
        let weeks = [(MONDAY, &days), (day(7), &days)];
        let got = report(weeks, &weigh_ins, None, None, Some(2000.0), day(30));

        let [older, later] = [0, 1].map(|at| estimate(got.weeks[at].1));
        assert!(older > later + 500.0, "{older} {later}");
        assert_eq!(got.estimated, (older + 2.0 * later) / 3.0);
        assert_eq!(got.confidence, 50);
        assert_eq!(got.over_target, got.estimated - 2000.0);
    }

    #[test]
    fn the_weight_goes_from_monday_to_monday() {
        let week = measured(&[(0, 80.0), (7, 79.3)], 30)[0].1;
        assert!((estimate(week) - (2000.0 + 0.7 * KCAL_PER_KG / 7.0)).abs() < 1e-9);
    }

    #[test]
    fn an_unfinished_week_is_left_out() {
        let weigh_ins = [(0, 80.0), (7, 79.0)];
        for today in [0, 3, 6] {
            assert!(measured(&weigh_ins, today).is_empty(), "{today}");
        }
        assert_eq!(measured(&weigh_ins, 7).len(), 1);
    }
}
