//! What the Statistics page shows of the last weeks. It writes nothing: a week the user never opened
//! counts as empty (DV-09).

use jiff::civil::Date;
use jiff::{ToSpan, tz::TimeZone};
use nutreek_domain::date::monday_of;
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::Meal;
use nutreek_domain::stats::{self, Week};
use nutreek_domain::tdee::{self, REPORT_WEEKS, Report, WeighIn};
use rusqlite::Connection;

use crate::weight::WeightLog;
use crate::{Error, Result, Write, users, water, weeks, weight, workout};

#[derive(Clone, Debug)]
pub struct Stats {
    /// The last 12, oldest first; the last is the current one.
    pub weeks: Vec<Week>,
    /// Those of these weeks, the oldest first.
    pub weights: Vec<WeightLog>,
    /// The measured expenditure.
    pub tdee: Report,
    /// The last days in a row close to their plan.
    pub streak_days: usize,
    /// How close each meal of the day stays to its plan: its name, the mean score, of how many.
    pub by_meal: Vec<(String, f64, usize)>,
}

pub fn stats(c: &Connection, user: UserId, today: Date) -> Result<Stats> {
    let current = monday_of(today);
    let mut plans: Vec<(Date, [Vec<Meal>; 7])> = Vec::with_capacity(REPORT_WEEKS);
    for back in (0..REPORT_WEEKS as i64).rev() {
        let monday = current.saturating_sub((7 * back).days());
        let days = match weeks::find(c, user, monday)? {
            Some(week) => weeks::load(c, user, week.id)?,
            None => Default::default(),
        };
        plans.push((monday, days));
    }
    let mut weeks = Vec::with_capacity(REPORT_WEEKS);
    for (monday, days) in &plans {
        let sunday = monday.saturating_add(6.days());
        let mut week = Week::of_plan(*monday, days, today);
        week.workouts = workout::range(c, user, *monday, sunday)?.len();
        week.workout_kcal = workout::kcal_burned(c, user, *monday, sunday)?;
        let so_far = sunday.min(today);
        week.water_ml = water::totals(c, user, *monday, so_far)?.values().sum();
        weeks.push(week);
    }

    let (from, to) = (plans[0].0, current.saturating_add(6.days()));
    // What can measure a week (DV-53): from the Monday before the first to the one after the current.
    let (first, last) = (from.saturating_sub(7.days()), to.saturating_add(1.day()));
    let mut weights = weight::range(c, user, first, last)?;
    let weigh_ins = weights.iter().map(|w| {
        let at = w.measured_at.to_zoned_datetime(TimeZone::UTC);
        Some(WeighIn {
            at: at.ok()?,
            kg: w.weight_kg,
        })
    });
    let weigh_ins: Vec<_> = weigh_ins.flatten().collect();
    weights.retain(|w| (from..=to).contains(&w.measured_at));
    let profile = users::get(c, user)?.profile;
    let by_monday = || plans.iter().map(|(monday, days)| (*monday, days));
    let tdee = tdee::report(
        by_monday(),
        &weigh_ins,
        profile.indices(today.year().into()).map(|(_, bmr)| bmr),
        profile.activity_level.as_deref(),
        profile.targets.kcal,
        today,
    );
    let by_meal = stats::by_meal(by_monday(), today).into_iter();
    Ok(Stats {
        weeks,
        weights,
        tdee,
        streak_days: stats::streak_days(by_monday(), today),
        by_meal: by_meal
            .map(|(name, s, n)| (name.to_owned(), s, n))
            .collect(),
    })
}

/// Makes the measured expenditure the kcal target; returns it, rounded.
pub fn accept_estimate(tx: &Write<'_>, user: UserId, estimate: f64) -> Result<f64> {
    let kcal = tdee::accepted_target(estimate).ok_or(Error::Invalid("estimate"))?;
    let mut profile = users::get(tx, user)?.profile;
    profile.targets.kcal = Some(kcal);
    users::update_profile(tx, user, &profile, None)?;
    Ok(kcal)
}
