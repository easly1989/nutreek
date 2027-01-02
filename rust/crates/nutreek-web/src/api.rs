//! `/api/v1`, for programs. The person is the one of the token.

use std::sync::Arc;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{Query, State};
use axum::http::header::{CONTENT_TYPE, RETRY_AFTER};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use jiff::{ToSpan, ZonedDateTime, civil::Date};
use nutreek_domain::body::is_weight;
use nutreek_domain::date::{monday_of, parse_day};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::{Unit, day_total};
use nutreek_store::users::User;
use nutreek_store::{Error, What, ingredients, water, weeks, weight, workout};
use serde_json::{Map, Value, json};

use crate::App;
use crate::log::{Level, log};

/// Who the request acts for: set by the guards, never by a handler.
#[derive(Clone)]
pub(crate) struct CurrentUser(pub Arc<User>);

impl CurrentUser {
    fn id(&self) -> Result<UserId, Response> {
        UserId::new(self.0.id).ok_or_else(|| error(StatusCode::UNAUTHORIZED, "invalid token"))
    }
}

type Answer = Result<Response, Response>;
type Shared = State<Arc<App>>;
type Pairs = Query<Vec<(String, String)>>;

/// As Go's encoder: safe inside HTML, with a line end.
pub(crate) fn encode(value: &Value) -> String {
    let mut out = value.to_string();
    for (from, to) in [
        ('<', "\\u003c"),
        ('>', "\\u003e"),
        ('&', "\\u0026"),
        ('\u{2028}', "\\u2028"),
        ('\u{2029}', "\\u2029"),
    ] {
        out = out.replace(from, to);
    }
    out + "\n"
}

pub(crate) fn answer(status: StatusCode, value: &Value) -> Response {
    let kind = [(CONTENT_TYPE, "application/json")];
    (status, kind, encode(value)).into_response()
}

pub(crate) fn error(status: StatusCode, message: &str) -> Response {
    answer(status, &json!({ "error": message }))
}

/// A database that is busy for too long is not a failure: the client may try again (DV-42).
pub(crate) fn failed(e: &Error, message: &str) -> Response {
    if matches!(e, Error::Busy) {
        let message = "the server is busy: try again";
        let mut res = error(StatusCode::SERVICE_UNAVAILABLE, message);
        let wait = HeaderValue::from_static("5");
        res.headers_mut().insert(RETRY_AFTER, wait);
        return res;
    }
    log(Level::Error, message, &[("err", e.to_string().into())]);
    error(StatusCode::INTERNAL_SERVER_ERROR, message)
}

/// Go writes whole numbers without ".0".
pub(crate) fn number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        json!(v as i64)
    } else {
        json!(v)
    }
}

fn round2(v: f64) -> Value {
    number((v * 100.0 + 0.5).trunc() / 100.0)
}

/// The first value of a parameter, empty when there is none.
fn param<'a>(pairs: &'a [(String, String)], name: &str) -> &'a str {
    let found = pairs.iter().find(|(n, _)| n == name);
    found.map_or("", |(_, value)| value)
}

pub(crate) async fn me(Extension(CurrentUser(user)): Extension<CurrentUser>) -> Response {
    let mut me = json!({
        "id": user.id,
        "email": user.email,
        "display_name": user.display_name,
        "role": if user.is_coach { "coach" } else { "user" },
    });
    let profile = &user.profile;
    for (name, value) in [
        ("weight_kg", profile.weight_kg),
        ("height_cm", profile.height_cm),
    ] {
        if let Some(value) = value.filter(|v| *v != 0.0) {
            me[name] = number(value);
        }
    }
    answer(StatusCode::OK, &me)
}

/// `?start=` is any day of the week, the current one by default.
pub(crate) async fn week(
    State(app): Shared,
    Extension(user): Extension<CurrentUser>,
    Query(query): Pairs,
) -> Answer {
    let user = user.id()?;
    let start = match param(&query, "start") {
        "" => ZonedDateTime::now().date(),
        text => parse_day(text).ok_or_else(|| {
            let message = "invalid start parameter (format YYYY-MM-DD)";
            error(StatusCode::BAD_REQUEST, message)
        })?,
    };
    let monday = monday_of(start);
    let fail = |e| failed(&e, "could not load the plan");
    let week = app.db.write(move |tx| weeks::open(tx, user, monday)).await;
    let id = week.map_err(fail)?.id;
    let days = app.db.read(move |c| weeks::load(c, user, id)).await;
    let days = days.map_err(fail)?;
    let days: Vec<_> = (0..)
        .zip(&days)
        .map(|(i, meals)| {
            let total = day_total(meals);
            json!({
                "date": monday.saturating_add(i64::days(i)).to_string(),
                "kcal": round2(total.kcal),
                "protein_g": round2(total.protein),
                "carbs_g": round2(total.carbs),
                "fat_g": round2(total.fat),
            })
        })
        .collect();
    let week = json!({ "week_start": monday.to_string(), "days": days });
    Ok(answer(StatusCode::OK, &week))
}

/// `?q=` and `?limit=`, 1 to 100, else 20.
pub(crate) async fn ingredients(
    State(app): Shared,
    Extension(user): Extension<CurrentUser>,
    Query(query): Pairs,
) -> Answer {
    let user = user.id()?;
    let q = param(&query, "q").to_owned();
    let limit = param(&query, "limit").parse().ok();
    let limit = limit.filter(|n| (1..=100).contains(n)).unwrap_or(20);
    let found = app
        .db
        .read(move |c| ingredients::search(c, user, &q, limit))
        .await;
    let found = found.map_err(|e| failed(&e, "could not search the ingredients"))?;
    let list = found.iter().map(|i| {
        let per_100 = i.food.per_100;
        let mut out = json!({
            "id": i.food.id,
            "name": i.food.name,
            "unit": match i.food.unit { Unit::Gram => "g", Unit::Milliliter => "ml" },
            "kcal_per_100": number(per_100.kcal),
            "protein_per_100": number(per_100.protein),
            "carbs_per_100": number(per_100.carbs),
            "fat_per_100": number(per_100.fat),
        });
        if let Some(brand) = i.brand.as_deref().filter(|b| !b.is_empty()) {
            out["brand"] = brand.into();
        }
        out
    });
    Ok(answer(StatusCode::OK, &Value::Array(list.collect())))
}

/// The JSON object of a request. As in Go: what follows it does not count, `null` is an empty one,
/// a name may have another case, and `null` is a field that is not there.
pub(crate) struct Fields(Map<String, Value>);

impl Fields {
    pub fn read(body: Result<Bytes, BytesRejection>) -> Result<Self, Response> {
        let body = body.map_err(|_| Self::invalid())?;
        let body = String::from_utf8_lossy(&body);
        let mut values = serde_json::Deserializer::from_str(&body).into_iter();
        match values.next() {
            Some(Ok(Value::Object(fields))) => Ok(Self(fields)),
            Some(Ok(Value::Null)) => Ok(Self(Map::new())),
            _ => Err(Self::invalid()),
        }
    }

    fn invalid() -> Response {
        error(StatusCode::BAD_REQUEST, "invalid JSON")
    }

    /// The default for a field that is not there; an error for one of another type.
    pub fn get<T: Default>(
        &self,
        name: &str,
        read: impl Fn(&Value) -> Option<T>,
    ) -> Result<T, Response> {
        let other_case = || self.0.iter().find(|(n, _)| n.eq_ignore_ascii_case(name));
        let value = self.0.get(name).or_else(|| other_case().map(|(_, v)| v));
        match value {
            None | Some(Value::Null) => Ok(T::default()),
            Some(value) => read(value).ok_or_else(Self::invalid),
        }
    }

    fn date(&self) -> Result<Date, Response> {
        let text = self.get("date", |v| v.as_str().map(str::to_owned))?;
        let message = "invalid date field (format YYYY-MM-DD)";
        parse_day(&text).ok_or_else(|| error(StatusCode::BAD_REQUEST, message))
    }
}

/// What is not positive is refused.
fn positive(n: i64, message: &str) -> Result<i64, Response> {
    (n > 0)
        .then_some(n)
        .ok_or_else(|| error(StatusCode::BAD_REQUEST, message))
}

/// The activities that can be logged, with the names of the fields Go gives them.
pub(crate) async fn activities(
    State(app): Shared,
    Extension(user): Extension<CurrentUser>,
) -> Answer {
    let user = user.id()?;
    let found = app.db.read(move |c| workout::activities(c, user)).await;
    let found = found.map_err(|e| failed(&e, "could not load the activities"))?;
    let list = found.iter().map(|a| {
        json!({
            "ID": a.id,
            "Code": a.code,
            "Name": a.name,
            "KcalPerHour": number(a.kcal_per_hour),
            "SortOrder": a.sort_order,
            "Custom": a.is_custom,
        })
    });
    Ok(answer(StatusCode::OK, &Value::Array(list.collect())))
}

pub(crate) async fn log_water(
    State(app): Shared,
    Extension(user): Extension<CurrentUser>,
    body: Result<Bytes, BytesRejection>,
) -> Answer {
    let user = user.id()?;
    let fields = Fields::read(body)?;
    let ml = fields.get("amount_ml", Value::as_i64)?;
    let date = fields.date()?;
    let ml = positive(ml, "amount_ml must be positive")?;
    // Far above any intake: past it the sum of a day could overflow (DV-155).
    if ml > 100_000 {
        let message = "amount_ml must be at most 100000";
        return Err(error(StatusCode::BAD_REQUEST, message));
    }
    let done = app.db.write(move |tx| water::log(tx, user, date, ml)).await;
    done.map_err(|e| failed(&e, "could not save the water intake"))?;
    Ok(answer(StatusCode::CREATED, &json!({ "ok": "true" })))
}

pub(crate) async fn log_weight(
    State(app): Shared,
    Extension(user): Extension<CurrentUser>,
    body: Result<Bytes, BytesRejection>,
) -> Answer {
    let user = user.id()?;
    let fields = Fields::read(body)?;
    let kg = fields.get("weight_kg", Value::as_f64)?;
    let date = fields.date()?;
    if !is_weight(kg) {
        return Err(error(StatusCode::BAD_REQUEST, "invalid weight_kg"));
    }
    let id = app
        .db
        .write(move |tx| weight::log(tx, user, date, kg, None))
        .await;
    let id = id.map_err(|e| failed(&e, "could not save the weight"))?;
    Ok(answer(StatusCode::CREATED, &json!({ "id": id })))
}

pub(crate) async fn log_workout(
    State(app): Shared,
    Extension(user): Extension<CurrentUser>,
    body: Result<Bytes, BytesRejection>,
) -> Answer {
    let user = user.id()?;
    let fields = Fields::read(body)?;
    let activity = fields.get("activity_id", Value::as_i64)?;
    let minutes = fields.get("duration_minutes", Value::as_i64)?;
    let date = fields.date()?;
    let activity = positive(activity, "activity_id is required")?;
    let minutes = positive(minutes, "duration_minutes must be positive")?;
    let id = app
        .db
        .write(move |tx| workout::log(tx, user, activity, date, minutes, "", None))
        .await;
    let id = id.map_err(|e| match e {
        Error::NotFound(What::Activity) => error(StatusCode::BAD_REQUEST, "unknown activity_id"),
        // More minutes than the table takes (DV-63).
        Error::Invalid("duration") => {
            let message = "duration_minutes must be at most 720";
            error(StatusCode::BAD_REQUEST, message)
        }
        e => failed(&e, "could not save the workout"),
    })?;
    Ok(answer(StatusCode::CREATED, &json!({ "id": id })))
}

#[test]
fn json_as_go_writes_it() {
    let value =
        json!({ "a": "<b>&\u{2028}", "n": number(12.0), "r": round2(1.005), "z": round2(2.349) });
    assert_eq!(
        encode(&value),
        "{\"a\":\"\\u003cb\\u003e\\u0026\\u2028\",\"n\":12,\"r\":1,\"z\":2.35}\n"
    );
}
