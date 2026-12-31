//! The weigh-ins of the user: the last ones, their chart, a new one and one to delete.

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use jiff::ToSpan;
use jiff::civil::Date;
use nutreek_domain::body::is_weight;
use nutreek_domain::date::{month, parse_day, short_date};
use nutreek_domain::number::decimal;
use nutreek_domain::tdee::weight_trend;
use nutreek_store::weight::{self, WeightLog};
use serde::Serialize;

use super::account::Me;
use super::profile::part_unread;
use super::settings::Sent;
use super::week::{Query, today};
use super::*;
use crate::layers::not_found;

const PAGE: &str = "/profile/peso";
/// The weigh-ins of the list; a day has one.
const LISTED: u32 = 365;
/// The first day a weigh-in can have (DV-196).
const FIRST_DAY: Date = Date::constant(1900, 1, 1);

/// What was typed in the dialog of a new one.
struct Typed {
    kg: String,
    date: String,
    note: String,
}

/// What `charts.js` reads, as Go writes it: on this page only the weight has values.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Charts {
    labels: (),
    target: u8,
    tdee: (),
    prot: (),
    carb: (),
    fat: (),
    adherence: (),
    workout: (),
    cheats: (),
    water: (),
    water_target: u8,
    weight_labels: Vec<String>,
    weight: Vec<serde_json::Value>,
}

impl Charts {
    fn new(lang: Lang, logs: &[WeightLog]) -> Self {
        // A whole number has no decimals, as in Go.
        let number = |kg: f64| match kg.fract() {
            0.0 => (kg as i64).into(),
            _ => kg.into(),
        };
        Self {
            labels: (),
            target: 0,
            tdee: (),
            prot: (),
            carb: (),
            fat: (),
            adherence: (),
            workout: (),
            cheats: (),
            water: (),
            water_target: 0,
            weight_labels: logs
                .iter()
                .map(|l| short_date(lang, l.measured_at))
                .collect(),
            weight: logs.iter().map(|l| number(l.weight_kg)).collect(),
        }
    }
}

#[derive(Template)]
#[template(path = "weight.html")]
struct Page {
    f: Frame,
    /// The newest first.
    logs: Vec<WeightLog>,
    today: Date,
    /// The days of the chart: 30, 90 or 365.
    range: i64,
    /// From the first to the last of the chart; empty without two.
    trend: String,
    charts: Option<Charts>,
    typed: Typed,
    error: String,
}

impl Page {
    /// "12 ottobre".
    fn day(&self, l: &WeightLog) -> String {
        let month = month(self.f.lang, l.measured_at);
        format!("{} {month}", l.measured_at.day())
    }

    fn kg(&self, l: &WeightLog) -> String {
        self.f.lang.dec(l.weight_kg, 1)
    }
}

/// The page, with what was typed and why it was refused, if it was.
async fn show(
    app: &App,
    user: &User,
    visit: &Visit,
    query: Option<String>,
    refused: Option<(Typed, String)>,
) -> Answer {
    let query = Query::of(&query.unwrap_or_default());
    let range = query.get("giorni").parse().ok();
    let range = range.filter(|n| [30, 90, 365].contains(n)).unwrap_or(90);
    let today = today();
    let look = visit.look(app, user, move |c, id| {
        let from = today.saturating_sub(range.days());
        Ok((
            weight::last(c, id, LISTED)?,
            weight::range(c, id, from, today)?,
        ))
    });
    let (logs, drawn) = look.await?;
    let (trend, charts) = match &drawn[..] {
        [first, .., last] => {
            let span = last.measured_at.duration_since(first.measured_at);
            let trend = weight_trend(visit.lang, last.weight_kg - first.weight_kg, span);
            (trend, Some(Charts::new(visit.lang, &drawn)))
        }
        _ => (String::new(), None),
    };
    let status = match refused {
        Some(_) => StatusCode::UNPROCESSABLE_ENTITY,
        None => StatusCode::OK,
    };
    let (mut typed, error) = refused.unwrap_or_else(|| {
        let [kg, date, note] = Default::default();
        (Typed { kg, date, note }, String::new())
    });
    if typed.date.is_empty() {
        typed.date = today.to_string();
    }
    let page = Page {
        f: visit.frame(app).await,
        logs,
        today,
        range,
        trend,
        charts,
        typed,
        error,
    };
    Ok(visit.page(status, &page))
}

/// `GET /profile/peso`.
pub(crate) async fn page(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
) -> Answer {
    show(&app, &user, &visit, query, None).await
}

/// `POST /profile/peso`: the weight of a day, in place of the one it had.
pub(crate) async fn log(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    RawQuery(query): RawQuery,
    sent: Sent,
) -> Answer {
    part_unread(&visit, &sent)?;
    let get = |name| sent.get(name).trim().to_owned();
    let typed = Typed {
        kg: get("weight_kg"),
        date: get("measured_at"),
        note: get("note"),
    };
    drop(sent); // as in `login`
    let date = parse_day(&typed.date).filter(|d| (FIRST_DAY..=today()).contains(d));
    let kg = decimal(&typed.kg).ok().filter(|kg| is_weight(*kg));
    let long = typed.note.chars().count() > weight::MAX_NOTE;
    let (date, kg) = match (date, kg) {
        (Some(date), Some(kg)) if !long => (date, kg),
        (date, kg) => {
            let why = match (date, kg) {
                (None, _) => "weight.error.date",
                (_, None) => "weight.error.weight",
                _ => "weight.error.note_too_long",
            };
            let max = weight::MAX_NOTE.to_string();
            let why = i18n::fill(visit.lang, why, &[("Max", &max)]);
            return show(&app, &user, &visit, query, Some((typed, why))).await;
        }
    };
    let save = visit.act(&app, &user, move |tx, row, id| {
        let note = Some(&*typed.note).filter(|n| !n.is_empty());
        weight::log(tx, id, date, kg, note)?;
        sessions::put(tx, row, "flash", "weight.flash.saved")
    });
    save.await?;
    Ok(see_other(PAGE))
}

/// `POST /profile/peso/{id}/delete`. That of another account answers as one that is not there.
pub(crate) async fn delete(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    log: Result<Path<i64>, PathRejection>,
) -> Answer {
    let Ok(Path(log)) = log else {
        return Ok(not_found());
    };
    let done = visit.act(&app, &user, move |tx, row, id| {
        match weight::delete(tx, id, log) {
            Err(Error::NotFound(What::WeightLog)) => return Ok(false),
            done => done?,
        }
        sessions::put(tx, row, "flash", "weight.flash.deleted")?;
        Ok(true)
    });
    Ok(if done.await? {
        see_other(PAGE)
    } else {
        not_found()
    })
}
