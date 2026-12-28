//! The week page: what the templates need, from a week of the store.
//!
//! The templates are those of the Go app for a signed-in user, with its markup and classes, for the
//! page and for the parts of it that change. Left out: the demo and the update notices. The walking
//! skeleton renders the same page for who is not signed in, with empty CSRF inputs: it has no POST.

use std::collections::HashMap;

use askama::Template;
use axum::http::HeaderMap;
use jiff::{ToSpan, civil::Date};
use nutreek_domain::format::{Lang, ring_dash};
use nutreek_domain::household::{self as rules, ratio};
use nutreek_domain::nutrition::{self, Adherence, Macros, Meal, MealItem};
use nutreek_domain::progress::{Bar, Progress, Water};
use nutreek_domain::{date, i18n};
use nutreek_store::household::{Changes, Person};
use nutreek_store::templates::Template as MealTemplate;
use nutreek_store::{Week, Workout};

use crate::auth::{Frame, initial};
use crate::cookies::Appearance;
use crate::escape::filters;

/// A number in a template: askama passes fields by reference and results by value.
trait Number {
    fn get(&self) -> f64;
}

impl Number for f64 {
    fn get(&self) -> f64 {
        *self
    }
}

impl<T: Number> Number for &T {
    fn get(&self) -> f64 {
        (**self).get()
    }
}

struct Day {
    date: Date,
    /// "past", "today" or "future".
    state: &'static str,
    selected: bool,
    meals: Vec<Meal>,
    total: Macros,
    progress: Option<Progress>,
    adherence: Adherence,
    workouts: Vec<Workout>,
    workout_kcal: f64,
    water: Water,
    /// The owner and each other person; empty without a household.
    people: Vec<Share>,
}

/// What a person of the household eats, of a day or of a meal, against their goal of the day.
struct Share {
    name: String,
    /// 0 is the owner.
    color: usize,
    macros: Macros,
    target: f64,
}

impl Share {
    fn pct(&self) -> i64 {
        rules::bar(self.macros.kcal, self.target).0
    }

    fn over(&self) -> bool {
        rules::bar(self.macros.kcal, self.target).1
    }
}

/// Whether a person eats a meal.
struct Skip {
    person: i64,
    name: String,
    color: usize,
    skipped: bool,
}

/// What a person eats of a row.
struct Portion {
    name: String,
    color: usize,
    quantity: f64,
    unit: String,
    /// Set by hand.
    manual: bool,
    macros: Macros,
}

impl Portion {
    fn weighed(&self) -> bool {
        self.unit == "g" || self.unit == "ml"
    }
}

/// The people who share the week of the account, and what each eats of it.
#[derive(Default)]
pub struct Household {
    days: [Vec<Share>; 7],
    /// By meal, without the reminders; the owner first.
    totals: HashMap<i64, Vec<Share>>,
    skips: HashMap<i64, Vec<Skip>>,
    /// By row, of the meals without cheats.
    rows: HashMap<i64, Vec<Portion>>,
}

impl Household {
    /// `owner` and `base` are the name and the kcal goal of the account; `units` those the rows are
    /// kept in.
    pub fn new(
        lang: Lang,
        owner: &str,
        base: f64,
        people: &[Person],
        mut changes: Changes,
        units: &HashMap<i64, String>,
        week: &[Vec<Meal>; 7],
    ) -> Self {
        let mut out = Self::default();
        if people.is_empty() {
            return out;
        }
        let people: Vec<_> = people
            .iter()
            .map(|p| {
                let rule = rules::Person {
                    ratio: ratio(p.target_kcal, base),
                    quantities: changes.quantities.remove(&p.id).unwrap_or_default(),
                    skipped: changes.skipped.remove(&p.id).unwrap_or_default(),
                };
                (p, rule)
            })
            .collect();
        let share = |name: &str, color, macros, target| Share {
            name: name.to_owned(),
            color,
            macros,
            target,
        };
        let shares = |own: Macros, of: &dyn Fn(&rules::Person) -> Macros| {
            let mut all = vec![share(owner, 0, own, base)];
            let others = people.iter().enumerate();
            all.extend(others.map(|(i, (p, rule))| share(&p.name, i + 1, of(rule), p.target_kcal)));
            all
        };
        for (day, meals) in week.iter().enumerate() {
            out.days[day] = shares(nutrition::day_total(meals), &|rule| rule.day_macros(meals));
            for meal in meals.iter().filter(|m| !m.is_reminder) {
                let totals = shares(meal.macros(), &|rule| rule.meal_macros(meal));
                out.totals.insert(meal.id, totals);
                let skips = people.iter().enumerate();
                let skips = skips.map(|(i, (p, rule))| Skip {
                    person: p.id,
                    name: p.name.clone(),
                    color: i + 1,
                    skipped: rule.skipped.contains(&meal.id),
                });
                out.skips.insert(meal.id, skips.collect());
                // What was eaten instead counts by the ratio: the rows are nobody's.
                if !meal.cheats.is_empty() {
                    continue;
                }
                for item in &meal.items {
                    let unit = if item.recipe().is_some() {
                        i18n::t(lang, "picker.servings_unit")
                    } else if item.pieces {
                        i18n::t(lang, "picker.piece")
                    } else {
                        units.get(&item.id).cloned().unwrap_or_default()
                    };
                    let portions = people.iter().enumerate();
                    let portions = portions.map(|(i, (p, rule))| Portion {
                        name: p.name.clone(),
                        color: i + 1,
                        quantity: rule.quantity(meal.id, item),
                        unit: unit.clone(),
                        manual: rule.quantities.contains_key(&item.id),
                        macros: rule.item_macros(meal.id, item),
                    });
                    out.rows.insert(item.id, portions.collect());
                }
            }
        }
        out
    }
}

/// The ways to fill a week without food.
pub struct EmptyWeek {
    pub templates: Vec<MealTemplate>,
    /// The meals of the week before that are not reminders.
    pub prev_meals: i64,
    /// There is a nutrition plan to make the week from.
    pub generate: bool,
    /// The account has the feature that does it.
    pub auto_plan: bool,
}

impl Day {
    /// A day with only reminders reads as empty.
    fn has_food(&self) -> bool {
        self.meals.iter().any(|m| !m.is_reminder)
    }

    fn any_exceeds(&self) -> bool {
        self.progress.is_some_and(|p| p.any_exceeds())
    }

    fn kcal_target(&self) -> f64 {
        self.progress.map_or(0.0, |p| p.kcal.target)
    }

    fn kcal_pct(&self) -> String {
        format!("{:.0}", self.progress.map_or(0.0, |p| p.kcal.pct()))
    }
}

#[derive(Template)]
#[template(path = "today.html")]
pub struct Today {
    pub f: Frame,
    week_start: Date,
    prev_week: Date,
    next_week: Date,
    days: [Day; 7],
    total: Macros,
    /// Days with at least one meal that is not a reminder.
    planned_days: usize,
    /// A part sent after a change: the tab and the totals replace those on the page.
    pub oob: bool,
    /// The place of another day whose tab goes with the card: where a row was moved to.
    pub also: Option<usize>,
    pub empty: Option<EmptyWeek>,
    totals: HashMap<i64, Vec<Share>>,
    skips: HashMap<i64, Vec<Skip>>,
    rows: HashMap<i64, Vec<Portion>>,
}

/// The name of a built-in activity is translated, the user's own is not.
pub(crate) fn activity_name(lang: Lang, code: &str, name: &str) -> String {
    if code.is_empty() {
        return name.to_owned();
    }
    i18n::t_or(lang, &format!("reference.activity.{code}"), name)
}

/// The water of one day, which is all that logging it answers.
#[derive(Template)]
#[template(path = "water_widget.html")]
pub struct WaterWidget {
    pub f: Frame,
    pub day: WaterDay,
}

pub struct WaterDay {
    pub date: Date,
    pub water: Water,
}

impl WaterWidget {
    fn t(&self, key: &str) -> String {
        self.f.t(key)
    }

    fn liters(&self, ml: &i64) -> String {
        self.f.lang.liters(*ml)
    }
}

/// What a change of a day answers: its card, its tab and the totals of the week.
#[derive(Template)]
#[template(path = "day_mutation.html")]
pub struct DayMutation(pub Today);

impl std::ops::Deref for DayMutation {
    type Target = Today;

    fn deref(&self) -> &Today {
        &self.0
    }
}

impl Today {
    /// `open` is the day asked for; outside the week, today or else Monday is open.
    pub fn new(week: Week, monday: Date, today: Date, open: Option<Date>) -> Self {
        let dates: [Date; 7] = std::array::from_fn(|i| monday.saturating_add((i as i64).days()));
        let in_week = |d: &Date| dates.contains(d);
        let open = open.filter(in_week).or(Some(today).filter(in_week));
        let open = open.unwrap_or(monday);

        let user = week.user;
        let total = nutrition::week_total(&week.meals);
        let mut meals = week.meals.into_iter();
        let mut workouts = week.workouts.into_iter();
        let days = std::array::from_fn(|i| {
            let meals = meals.next().unwrap_or_default();
            let total = nutrition::day_total(&meals);
            let workout_kcal = week.workout_kcal[i];
            let targets = if user.workouts_in_goal {
                user.targets.raised_by(workout_kcal)
            } else {
                user.targets
            };
            Day {
                date: dates[i],
                state: match dates[i].cmp(&today) {
                    std::cmp::Ordering::Less => "past",
                    std::cmp::Ordering::Equal => "today",
                    std::cmp::Ordering::Greater => "future",
                },
                selected: dates[i] == open,
                total,
                progress: Progress::new(total, targets),
                adherence: nutrition::adherence(&meals),
                meals,
                workouts: workouts.next().unwrap_or_default(),
                workout_kcal,
                water: Water::new(week.water_ml[i], user.water_target_ml),
                people: Vec::new(),
            }
        });
        Self {
            f: Frame {
                // Go follows the browser when the user chose no language; here it is English.
                lang: Lang::parse(&user.locale).unwrap_or(Lang::En),
                look: Appearance::of(&HeaderMap::new()),
                csrf: String::new(),
                path: "/".to_owned(),
                flash: String::new(),
                registration: false,
                name: user.display_name,
                keep_awake: user.keep_awake,
                tour: false,
            },
            week_start: monday,
            prev_week: monday.saturating_sub(7.days()),
            next_week: monday.saturating_add(7.days()),
            planned_days: days.iter().filter(|d| d.has_food()).count(),
            days,
            total,
            oob: false,
            also: None,
            empty: None,
            totals: HashMap::new(),
            skips: HashMap::new(),
            rows: HashMap::new(),
        }
    }

    pub fn set_household(&mut self, household: Household) {
        for (day, people) in self.days.iter_mut().zip(household.days) {
            day.people = people;
        }
        self.totals = household.totals;
        self.skips = household.skips;
        self.rows = household.rows;
    }

    fn also_day(&self) -> Option<&Day> {
        self.also.and_then(|day| self.days.get(day))
    }

    fn meal_totals(&self, meal: &i64) -> &[Share] {
        self.totals.get(meal).map_or(&[], Vec::as_slice)
    }

    fn meal_skips(&self, meal: &i64) -> &[Skip] {
        self.skips.get(meal).map_or(&[], Vec::as_slice)
    }

    /// Cheats have their own ids: none of them has portions.
    fn portions(&self, item: &i64, cheat: &bool) -> &[Portion] {
        let rows = (!*cheat).then(|| self.rows.get(item)).flatten();
        rows.map_or(&[], Vec::as_slice)
    }

    /// Any meal, a reminder too.
    fn has_meals(&self) -> bool {
        self.days.iter().any(|d| !d.meals.is_empty())
    }

    fn letter(&self, name: &str) -> String {
        initial(name)
    }

    fn dec(&self, v: impl Number) -> String {
        self.f.lang.dec(v.get(), 1)
    }

    /// The week before, as "12–18 ottobre".
    fn prev_range(&self) -> String {
        date::weeks_range(self.f.lang, self.prev_week, 1)
    }

    fn copy_desc(&self, count: &i64) -> String {
        let range = [("Range", self.prev_range())];
        let args = range
            .each_ref()
            .map(|(name, value)| (*name, value.as_str()));
        i18n::fill_count(self.f.lang, "week.copy_desc", *count, &args)
    }

    fn selected(&self) -> &Day {
        self.days
            .iter()
            .find(|d| d.selected)
            .unwrap_or(&self.days[0])
    }

    fn t(&self, key: &str) -> String {
        self.f.t(key)
    }

    /// `t` with one placeholder.
    fn t1(&self, key: &str, name: &str, value: impl AsRef<str>) -> String {
        self.f.t1(key, name, value.as_ref())
    }

    fn num(&self, v: impl Number) -> String {
        self.f.lang.num(v.get())
    }

    fn liters(&self, ml: &i64) -> String {
        self.f.lang.liters(*ml)
    }

    fn title(&self) -> String {
        let range = date::weeks_range(self.f.lang, self.week_start, 1);
        self.t1("week.title", "Range", range)
    }

    /// `key` with the four numbers of `m`.
    fn with_macros(&self, key: &str, m: Macros) -> String {
        i18n::fill(
            self.f.lang,
            key,
            &[
                ("Kcal", &self.f.lang.num(m.kcal)),
                ("Protein", &self.f.lang.num(m.protein)),
                ("Carbs", &self.f.lang.num(m.carbs)),
                ("Fat", &self.f.lang.num(m.fat)),
            ],
        )
    }

    fn week_total_title(&self) -> String {
        self.with_macros("week.total_title", self.total)
    }

    fn macros_summary(&self, m: &Macros) -> String {
        self.with_macros("week.macros_summary", *m)
    }

    fn week_summary(&self) -> String {
        let average = self.total.kcal / self.planned_days as f64;
        let kcal = self.f.lang.num(average);
        i18n::fill_count(
            self.f.lang,
            "week.summary",
            self.planned_days as i64,
            &[("Kcal", &kcal)],
        )
    }

    fn day_title(&self, day: &Day) -> String {
        format!(
            "{} {}",
            date::weekday(self.f.lang, day.date),
            day.date.day()
        )
    }

    /// The first `letters` of the day's name.
    fn day_name(&self, day: &Day, letters: usize) -> String {
        date::prefix(&date::weekday(self.f.lang, day.date), letters)
    }

    fn ring_label(&self, kcal: &Bar) -> String {
        i18n::fill(
            self.f.lang,
            "week.ring_label",
            &[
                ("Actual", &self.f.lang.num(kcal.actual)),
                ("Target", &self.f.lang.num(kcal.target)),
            ],
        )
    }

    fn ring_dash(&self, kcal: &Bar) -> String {
        ring_dash(kcal.pct())
    }

    fn adherence_title(&self, day: &Day) -> String {
        let pct = format!("{:+.0}", day.adherence.kcal_diff_pct);
        self.t1("week.adherence_title", "Pct", pct)
    }

    fn adherence_score(&self, day: &Day) -> String {
        let score = format!("{:.0}", day.adherence.score);
        self.t1("week.adherence", "Score", score)
    }

    fn activity(&self, w: &Workout) -> String {
        activity_name(self.f.lang, &w.code, &w.name)
    }

    /// How much of a row is eaten: "2 of 4 servings", "3 pc", "80 g".
    fn quantity(&self, item: &MealItem) -> String {
        if let Some(recipe) = item.recipe() {
            return i18n::fill(
                self.f.lang,
                "week.recipe_servings",
                &[
                    ("Qty", &self.f.lang.dec(item.quantity, 2)),
                    ("Servings", &recipe.servings.to_string()),
                ],
            );
        }
        let Some(ingredient) = item.ingredient() else {
            return String::new();
        };
        if item.piece_grams().is_some() {
            let pieces = self.f.lang.dec(item.quantity, 2);
            return format!("{pieces} {}", self.t("week.piece"));
        }
        format!("{} {}", self.f.lang.num(item.quantity), ingredient.unit)
    }
}
