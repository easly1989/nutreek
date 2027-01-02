//! The statistics of the last weeks, and the measured expenditure taken as the calorie goal.

use jiff::ToSpan;
use jiff::civil::Date;
use nutreek_domain::date::{month, short_date, weeks_range};
use nutreek_domain::stats::{Summary, Week};
use nutreek_domain::tdee::weight_trend;
use nutreek_store::report::{self, Stats};
use serde::Serialize;
use serde_json::Value;

use super::account::Me;
use super::settings::Sent;
use super::week::{said, today};
use super::*;
use crate::api::number;
use crate::routes::has_feature;

/// A figure at the top of the page.
struct Tile {
    label: String,
    /// `None` without anything to work it out from.
    value: Option<String>,
    unit: String,
    sub: String,
}

/// What `charts.js` reads, a value for each week, as Go writes it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Charts {
    labels: Vec<String>,
    target: Value,
    tdee: Vec<Option<Value>>,
    prot: Vec<Value>,
    carb: Vec<Value>,
    fat: Vec<Value>,
    adherence: Vec<Option<Value>>,
    workout: Vec<Value>,
    cheats: Vec<usize>,
    water: Vec<Value>,
    water_target: Value,
    /// One for each weigh-in; `null` without any.
    weight_labels: Option<Vec<String>>,
    weight: Option<Vec<Value>>,
}

impl Charts {
    fn new(lang: Lang, stats: &Stats, goal: f64, water_goal_l: f64) -> Self {
        let weeks = &stats.weeks;
        let each = |f: &dyn Fn(&Week) -> f64| weeks.iter().map(|w| number(f(w))).collect();
        let known = |f: &dyn Fn(&Week) -> Option<f64>| {
            let values = weeks.iter().map(|w| f(w).map(number));
            values.collect()
        };
        let weights = Some(&stats.weights).filter(|logs| !logs.is_empty());
        Self {
            labels: weeks.iter().map(|w| short_date(lang, w.monday)).collect(),
            target: number(goal),
            tdee: known(&|w| w.measured_kcal(&stats.tdee)),
            prot: each(&|w| w.energy_per_day()[0]),
            carb: each(&|w| w.energy_per_day()[1]),
            fat: each(&|w| w.energy_per_day()[2]),
            adherence: known(&|w| w.adherence),
            workout: each(&|w| w.workout_kcal),
            cheats: weeks.iter().map(|w| w.cheats).collect(),
            water: each(&Week::water_l_per_day),
            water_target: number(water_goal_l),
            weight_labels: weights.map(|logs| {
                let days = logs.iter().map(|l| short_date(lang, l.measured_at));
                days.collect()
            }),
            weight: weights.map(|logs| logs.iter().map(|l| number(l.weight_kg)).collect()),
        }
    }
}

fn tiles(lang: Lang, stats: &Stats, means: &Summary, goal: f64, water_goal_l: f64) -> [Tile; 5] {
    let t = |key| i18n::t(lang, key);
    let with = |key, value: &str| i18n::fill(lang, key, &[("Value", value)]);
    let target = |goal: f64, text: String| match goal > 0.0 {
        true => with("stats.tile.target", &text),
        false => String::new(),
    };
    let weight = match &stats.weights[..] {
        [] => t("stats.tile.no_weigh_in"),
        [_] => t("stats.tile.one_weigh_in"),
        [first, .., last] => {
            let span = last.measured_at.duration_since(first.measured_at);
            weight_trend(lang, last.weight_kg - first.weight_kg, span)
        }
    };
    let burned = means.workout_kcal.map(|kcal| lang.num(kcal));
    let burned = burned.map(|kcal| with("stats.tile.kcal_avg", &kcal));
    let clean = Some(stats.streak_days as i64).filter(|days| *days > 0);
    let clean = clean.map(|days| i18n::fill_count(lang, "stats.tile.days_clean", days, &[]));
    [
        Tile {
            label: t("stats.tile.avg_day"),
            value: means.kcal.map(|kcal| lang.num(kcal)),
            unit: "kcal".to_owned(),
            sub: target(goal, lang.num(goal)),
        },
        Tile {
            label: t("stats.weight.title"),
            value: stats.weights.last().map(|l| lang.dec(l.weight_kg, 1)),
            unit: "kg".to_owned(),
            sub: weight,
        },
        Tile {
            label: t("stats.workout.title"),
            value: means.workouts.map(|n| lang.dec(n, 1)),
            unit: t("stats.tile.per_week"),
            sub: burned.unwrap_or_default(),
        },
        Tile {
            label: t("stats.cheats.title"),
            value: means.cheats.map(|n| lang.dec(n, 1)),
            unit: t("stats.tile.per_week"),
            sub: clean.unwrap_or_default(),
        },
        Tile {
            label: t("stats.water.title"),
            value: means.water_l.map(|l| lang.dec(l, 1)),
            unit: t("stats.water.unit"),
            sub: target(water_goal_l, format!("{} l", lang.dec(water_goal_l, 1))),
        },
    ]
}

/// The estimate as the form of the page sends it back.
fn plain(v: f64) -> String {
    format!("{v:.0}")
}

#[derive(Template)]
#[template(path = "stats.html")]
struct Page {
    f: Frame,
    stats: Stats,
    means: Summary,
    tiles: [Tile; 5],
    charts: Charts,
    /// 0 without one.
    goal: f64,
    /// Whether the user can take the estimate as the goal.
    premium: bool,
}

impl Page {
    fn num(&self, v: &f64) -> String {
        self.f.lang.num(*v)
    }

    fn plain(&self, v: &f64) -> String {
        plain(*v)
    }

    fn range(&self) -> String {
        let lang = self.f.lang;
        let day = |day: Date| format!("{} {}", day.day(), month(lang, day));
        let weeks = &self.stats.weeks;
        let from = weeks.first().map(|w| day(w.monday));
        let to = weeks.last();
        let to = to.map(|w| day(w.monday.saturating_add(6.days())));
        let args = [
            ("From", &*from.unwrap_or_default()),
            ("To", &*to.unwrap_or_default()),
        ];
        i18n::fill(lang, "stats.range", &args)
    }

    fn week(&self, w: &Week) -> String {
        weeks_range(self.f.lang, w.monday, 1)
    }

    fn weigh_ins(&self) -> String {
        let count = self.stats.weights.len() as i64;
        i18n::fill_count(self.f.lang, "stats.weight.count", count, &[])
    }

    /// The estimate week by week: a line needs two.
    fn has_estimates(&self) -> bool {
        self.stats.tdee.estimated > 0.0 && self.charts.tdee.iter().flatten().count() >= 2
    }

    fn any(&self, f: impl Fn(&Week) -> bool) -> bool {
        self.stats.weeks.iter().any(f)
    }

    fn has_adherence(&self) -> bool {
        self.any(|w| w.adherence.is_some())
    }

    fn has_workouts(&self) -> bool {
        self.any(|w| w.workout_kcal > 0.0)
    }

    fn has_cheats(&self) -> bool {
        self.any(|w| w.cheats > 0)
    }
}

/// `GET /stats`.
pub(crate) async fn page(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let look = visit.look(&app, &user, |c, id| {
        Ok((report::stats(c, id, today())?, users::get(c, id)?))
    });
    let (stats, now) = look.await?;
    let goal = now.profile.targets.kcal.unwrap_or_default();
    let water_goal_l = now.water_target_ml as f64 / 1000.0;
    let means = Summary::new(&stats.weeks);
    let page = Page {
        f: visit.frame(&app).await,
        tiles: tiles(visit.lang, &stats, &means, goal, water_goal_l),
        charts: Charts::new(visit.lang, &stats, goal, water_goal_l),
        stats,
        means,
        goal,
        premium: has_feature(&app, Some(&user), "tdee_adaptive").await,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// `POST /tdee/accept`: the estimate the page showed becomes the goal. It is worked out again here: the
/// form only says which one the user saw (DV-215). That reads all the weeks, so it does not hold the
/// only writer.
pub(crate) async fn accept(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    sent: Sent,
) -> Answer {
    let seen: Option<f64> = sent.get("estimated_tdee").parse().ok();
    let Some(seen) = seen.filter(|kcal| (500.0..=8000.0).contains(kcal)) else {
        let why = "stats.tdee.invalid";
        return Ok(said(&visit, StatusCode::BAD_REQUEST, why));
    };
    drop(sent); // as in `login`
    let lang = visit.lang;
    let look = visit.look(&app, &user, |c, id| {
        Ok(report::stats(c, id, today())?.tdee.estimated)
    });
    let same = plain(look.await?) == seen.to_string();
    let done = visit.act(&app, &user, move |tx, row, id| {
        if !same {
            return sessions::put(tx, row, "flash", "stats.tdee.changed");
        }
        let kcal = plain(report::accept_estimate(tx, id, seen)?);
        let message = i18n::fill(lang, "stats.flash.target_updated", &[("Kcal", &kcal)]);
        sessions::put(tx, row, "flash", &message)
    });
    done.await?;
    Ok(see_other("/stats"))
}
