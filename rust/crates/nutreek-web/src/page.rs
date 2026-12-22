//! The Today page: what the templates need, from a week of the store.
//!
//! The templates are those of the Go app for a signed-in user, with its markup and classes. Left
//! out because the walking skeleton cannot reach them: the household, the tour, the demo, update
//! notices, flash messages and the empty week. The CSRF inputs stay, empty: there is no POST.

use askama::Template;
use jiff::{ToSpan, civil::Date};
use nutreek_domain::format::{Lang, ring_dash};
use nutreek_domain::nutrition::{self, Adherence, Macros, Meal, MealItem};
use nutreek_domain::progress::{Bar, Progress, Water};
use nutreek_store::{Week, Workout};

use crate::{assets, i18n};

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
    lang: Lang,
    user_name: String,
    keep_awake: bool,
    week_start: Date,
    prev_week: Date,
    next_week: Date,
    days: [Day; 7],
    total: Macros,
    /// Days with at least one meal that is not a reminder.
    planned_days: usize,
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
            }
        });
        Self {
            // Go follows the browser when the user chose no language; here it is English.
            lang: if user.locale == "it" {
                Lang::It
            } else {
                Lang::En
            },
            user_name: user.display_name,
            keep_awake: user.keep_awake,
            week_start: monday,
            prev_week: monday.saturating_sub(7.days()),
            next_week: monday.saturating_add(7.days()),
            planned_days: days.iter().filter(|d| d.has_food()).count(),
            days,
            total,
        }
    }

    fn selected(&self) -> &Day {
        self.days
            .iter()
            .find(|d| d.selected)
            .unwrap_or(&self.days[0])
    }

    fn t(&self, key: &str) -> String {
        i18n::t(self.lang, key)
    }

    /// `t` with one placeholder.
    fn t1(&self, key: &str, name: &str, value: impl AsRef<str>) -> String {
        i18n::fill(self.lang, key, &[(name, value.as_ref())])
    }

    fn num(&self, v: impl Number) -> String {
        self.lang.num(v.get())
    }

    fn liters(&self, ml: &i64) -> String {
        self.lang.liters(*ml)
    }

    /// A string literal for a script, escaped as html/template does.
    fn js(&self, text: impl AsRef<str>) -> String {
        let mut out = String::from("\"");
        for c in text.as_ref().chars() {
            match c {
                '\\' => out.push_str("\\\\"),
                '/' => out.push_str("\\/"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '"'
                | '&'
                | '\''
                | '+'
                | '<'
                | '>'
                | '`'
                | '\0'..='\x1f'
                | '\u{2028}'
                | '\u{2029}' => {
                    out.push_str(&format!("\\u{:04x}", u32::from(c)));
                }
                _ => out.push(c),
            }
        }
        out + "\""
    }

    fn asset(&self, path: &str) -> String {
        format!("/static/{path}?v={}", self.build())
    }

    fn build(&self) -> &'static str {
        &assets::VERSION
    }

    /// The letter of the avatar.
    fn initial(&self) -> String {
        let first = self.user_name.trim().chars().next();
        let Some(first) = first else {
            return "?".to_owned();
        };
        // Go maps one letter to one letter: "ß" stays, it does not become "SS".
        let mut upper = first.to_uppercase();
        match (upper.next(), upper.next()) {
            (Some(c), None) => c.to_string(),
            _ => first.to_string(),
        }
    }

    fn title(&self) -> String {
        let (start, end) = (self.week_start, self.week_start.saturating_add(6.days()));
        let key = if start.year() != end.year() {
            "format.range.cross_year"
        } else if start.month() != end.month() {
            "format.range.cross_month"
        } else {
            "format.range.same_month"
        };
        let month = |d: Date| self.t(MONTHS[usize::from(d.month().unsigned_abs()) - 1]);
        let range = i18n::fill(
            self.lang,
            key,
            &[
                ("StartDay", &start.day().to_string()),
                ("StartMonth", &month(start)),
                ("StartYear", &start.year().to_string()),
                ("EndDay", &end.day().to_string()),
                ("EndMonth", &month(end)),
                ("EndYear", &end.year().to_string()),
            ],
        );
        self.t1("week.title", "Range", range)
    }

    /// `key` with the four numbers of `m`.
    fn with_macros(&self, key: &str, m: Macros) -> String {
        i18n::fill(
            self.lang,
            key,
            &[
                ("Kcal", &self.lang.num(m.kcal)),
                ("Protein", &self.lang.num(m.protein)),
                ("Carbs", &self.lang.num(m.carbs)),
                ("Fat", &self.lang.num(m.fat)),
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
        let kcal = self.lang.num(average);
        i18n::fill_count(
            self.lang,
            "week.summary",
            self.planned_days,
            &[("Kcal", &kcal)],
        )
    }

    fn weekday(&self, date: Date) -> String {
        self.t(WEEKDAYS[usize::from(date.weekday().to_monday_zero_offset().unsigned_abs())])
    }

    fn day_title(&self, day: &Day) -> String {
        format!("{} {}", self.weekday(day.date), day.date.day())
    }

    /// The first `letters` of the day's name.
    fn day_name(&self, day: &Day, letters: usize) -> String {
        self.weekday(day.date).chars().take(letters).collect()
    }

    fn ring_label(&self, kcal: &Bar) -> String {
        i18n::fill(
            self.lang,
            "week.ring_label",
            &[
                ("Actual", &self.lang.num(kcal.actual)),
                ("Target", &self.lang.num(kcal.target)),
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

    /// The name of a built-in activity is translated, the user's own is not.
    fn activity(&self, w: &Workout) -> String {
        if w.code.is_empty() {
            return w.name.clone();
        }
        i18n::t_or(
            self.lang,
            &format!("reference.activity.{}", w.code),
            &w.name,
        )
    }

    /// How much of a row is eaten: "2 of 4 servings", "3 pc", "80 g".
    fn quantity(&self, item: &MealItem) -> String {
        if let Some(recipe) = item.recipe() {
            return i18n::fill(
                self.lang,
                "week.recipe_servings",
                &[
                    ("Qty", &self.lang.dec(item.quantity, 2)),
                    ("Servings", &recipe.servings.to_string()),
                ],
            );
        }
        let Some(ingredient) = item.ingredient() else {
            return String::new();
        };
        if item.piece_grams().is_some() {
            let pieces = self.lang.dec(item.quantity, 2);
            return format!("{pieces} {}", self.t("week.piece"));
        }
        format!("{} {}", self.lang.num(item.quantity), ingredient.unit)
    }
}
