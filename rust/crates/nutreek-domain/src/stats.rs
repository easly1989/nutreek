//! R-10 of specs/profile-tdee.md, with the streak of R-03: the numbers of the Statistics page. Its
//! texts are of the page.

use jiff::{ToSpan, civil::Date};

use crate::nutrition::{Adherence, Macros, Meal, adherence, streak, week_score, week_total};
use crate::tdee::{Report, days_logged};

/// A day counts for the streak from this score.
const GOOD_SCORE: f64 = 80.0;

/// A week of the page.
#[derive(Clone, Copy, Debug)]
pub struct Week {
    pub monday: Date,
    pub total: Macros,
    pub days_logged: usize,
    pub cheats: usize,
    /// 0 to 100; `None` when nothing was planned.
    pub adherence: Option<f64>,
    pub workouts: usize,
    pub workout_kcal: f64,
    pub water_ml: i64,
}

impl Week {
    /// The part that comes from the plan.
    pub fn of_plan(monday: Date, days: &[Vec<Meal>; 7]) -> Self {
        let scores = days.each_ref().map(|d| adherence(d));
        let meals = days.iter().flatten();
        Self {
            monday,
            total: week_total(days),
            days_logged: days_logged(days),
            cheats: meals.filter(|m| !m.cheats.is_empty()).count(),
            adherence: scores.iter().any(planned).then(|| week_score(&scores)),
            workouts: 0,
            workout_kcal: 0.0,
            water_ml: 0,
        }
    }

    /// The mean of a day with meals; zeros without any.
    pub fn per_day(&self) -> Macros {
        if self.days_logged == 0 {
            return Macros::default();
        }
        self.total.each(|v| v / self.days_logged as f64)
    }

    /// The energy of a day from protein, carbs and fat.
    pub fn energy_per_day(&self) -> [f64; 3] {
        let m = self.per_day();
        [m.protein * 4.0, m.carbs * 4.0, m.fat * 9.0]
    }

    /// The mean of the seven days.
    pub fn water_l_per_day(&self) -> f64 {
        self.water_ml as f64 / 7.0 / 1000.0
    }

    /// What was measured in the week, when anything was.
    pub fn measured_kcal(&self, report: &Report) -> Option<f64> {
        let week = report.weeks.iter().find(|(day, _)| *day == self.monday)?.1;
        Some(crate::tdee::estimate(week)).filter(|k| *k > 0.0)
    }
}

/// The means of the page; `None` without anything to take the mean of.
#[derive(Clone, Copy, Debug)]
pub struct Summary {
    /// By day with meals.
    pub kcal: Option<f64>,
    /// By week with meals, like the next two.
    pub workouts: Option<f64>,
    /// `None` also when no workout used any energy.
    pub workout_kcal: Option<f64>,
    pub cheats: Option<f64>,
    /// Litres a day, over the weeks with water.
    pub water_l: Option<f64>,
}

impl Summary {
    pub fn new(weeks: &[Week]) -> Self {
        let (mut kcal, mut days) = (0.0, 0);
        let (mut workouts, mut workout_kcal, mut cheats) = (0, 0.0, 0);
        let with_meals = weeks.iter().filter(|w| w.days_logged > 0);
        for w in with_meals.clone() {
            kcal += w.total.kcal;
            days += w.days_logged;
            workouts += w.workouts;
            workout_kcal += w.workout_kcal;
            cheats += w.cheats;
        }
        let with_water = weeks.iter().filter(|w| w.water_ml > 0);
        let water = with_water.clone().fold(0.0, |l, w| l + w.water_l_per_day());
        let mean = |sum: f64, n: usize| (n > 0).then(|| sum / n as f64);
        let n = with_meals.count();
        Self {
            kcal: mean(kcal, days),
            workouts: mean(workouts as f64, n),
            workout_kcal: mean(workout_kcal, n).filter(|_| workout_kcal > 0.0),
            cheats: mean(cheats as f64, n),
            water_l: mean(water, with_water.count()),
        }
    }
}

fn planned(day: &Adherence) -> bool {
    day.planned != Macros::default()
}

/// The last days in a row close to their plan, up to `today`. Days with nothing planned do not
/// count. The weeks are oldest first.
pub fn streak_days<'a>(
    weeks: impl IntoIterator<Item = (Date, &'a [Vec<Meal>; 7])>,
    today: Date,
) -> usize {
    let days = weeks.into_iter().flat_map(|(monday, days)| {
        let dates = (0..7).map(move |d| monday.saturating_add(d.days()));
        dates.zip(days)
    });
    let past = days.filter(|(date, _)| *date <= today);
    let scores = past.map(|(_, meals)| adherence(meals)).filter(planned);
    let scores: Vec<_> = scores.map(|a| a.score).collect();
    streak(&scores, GOOD_SCORE)
}

/// How close each meal of the day (by name) stays to its plan, the closest first: the mean score,
/// and of how many meals.
pub fn by_meal<'a>(meals: impl IntoIterator<Item = &'a Meal>) -> Vec<(&'a str, f64, usize)> {
    let mut out: Vec<(&str, f64, usize)> = Vec::new();
    for meal in meals {
        let day = adherence(std::slice::from_ref(meal));
        if !planned(&day) {
            continue;
        }
        match out.iter_mut().find(|(name, ..)| *name == meal.name) {
            Some((_, sum, n)) => {
                *sum += day.score;
                *n += 1;
            }
            None => out.push((&meal.name, day.score, 1)),
        }
    }
    for (_, score, n) in &mut out {
        *score /= *n as f64;
    }
    out.sort_by(|a, b| b.1.total_cmp(&a.1));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nutrition::{Food, Ingredient, MealItem, Unit};

    /// A meal of `planned` kcal, with `eaten` instead when that is given.
    fn meal(name: &str, planned: f64, eaten: Option<f64>) -> Meal {
        let row = |kcal| MealItem {
            id: 1,
            food: Food::Ingredient(Ingredient {
                id: 1,
                name: String::new(),
                unit: Unit::Gram,
                per_100: Macros {
                    kcal,
                    ..Macros::default()
                },
                unit_weight_g: None,
            }),
            quantity: 100.0,
            pieces: false,
            owner_skip: false,
        };
        Meal {
            id: 1,
            name: name.to_owned(),
            start_time: String::new(),
            end_time: String::new(),
            is_reminder: false,
            note: String::new(),
            items: vec![row(planned)],
            cheats: eaten.map(row).into_iter().collect(),
        }
    }

    /// As internal/app/stats_handlers.go adds them up.
    #[test]
    fn a_week_of_the_plan() {
        let mut days: [Vec<Meal>; 7] = Default::default();
        let reminder = Meal {
            is_reminder: true,
            items: Vec::new(),
            ..meal("Pill", 0.0, None)
        };
        days[0] = vec![
            meal("Lunch", 100.0, Some(150.0)),
            meal("Dinner", 100.0, None),
        ];
        days[1] = vec![reminder];
        days[3] = vec![meal("Lunch", 100.0, None)];
        days[5] = vec![meal("Lunch", 100.0, Some(300.0))];
        let monday = Date::constant(2026, 3, 2);
        let week = Week::of_plan(monday, &days);
        assert_eq!((week.days_logged, week.cheats), (3, 2));
        assert_eq!(week.adherence, Some((75.0 + 100.0 + 0.0) / 3.0));
        assert_eq!(week.per_day().kcal, 650.0 / 3.0);

        // Saturday broke it; before Saturday only Thursday counts, as Monday is below 80.
        let until = |day| streak_days([(monday, &days)], Date::constant(2026, 3, day));
        assert_eq!((until(8), until(6), until(2)), (0, 1, 0));

        let meals = by_meal(days.iter().flatten());
        assert_eq!(meals, [("Dinner", 100.0, 1), ("Lunch", 50.0, 3)]);
    }
}
