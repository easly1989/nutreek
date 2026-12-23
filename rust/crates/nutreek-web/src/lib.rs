//! The HTTP side of the walking skeleton (P04a): `GET /`, `GET /healthz` and `/static`.
//!
//! There is no sign-in: the page is the one of the user the process was started for.
#![forbid(unsafe_code)]

mod assets;
pub mod escape;
mod i18n;
mod page;

use std::sync::Arc;

use askama::Template;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::{Router, routing::get};
use jiff::{ToSpan, ZonedDateTime, civil::Date};
use nutreek_store::{Error, Store};

struct App {
    store: Store,
    user_id: i64,
}

pub fn router(store: Store, user_id: i64) -> Router {
    Router::new()
        .route("/", get(today))
        .route("/healthz", get(healthz))
        .route("/static/{*path}", get(assets::serve))
        .with_state(Arc::new(App { store, user_id }))
}

/// A date written exactly as YYYY-MM-DD.
fn parse_date(s: &str) -> Option<Date> {
    s.parse::<Date>().ok().filter(|d| d.to_string() == s)
}

/// `?start=` is any day of the week to show, `?day=` the day to open; both default to today.
async fn today(
    State(app): State<Arc<App>>,
    Query(query): Query<Vec<(String, String)>>,
) -> Response {
    let today = ZonedDateTime::now().date();
    // The first of a repeated parameter counts, as in Go.
    let get = |name| {
        query
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let start = get("start").and_then(|s| parse_date(s.trim()));
    let start = start.unwrap_or(today);
    let monday = start.saturating_sub(start.weekday().to_monday_zero_offset().days());
    let open = get("day").and_then(parse_date);

    let html = tokio::task::spawn_blocking(move || {
        let week = app.store.week(app.user_id, monday)?;
        Ok(page::Today::new(week, monday, today, open).render())
    });
    match html.await {
        Ok(Ok(Ok(html))) => Html(html).into_response(),
        Ok(Err(Error::NotInTheSkeleton(what))) => {
            (StatusCode::NOT_IMPLEMENTED, what).into_response()
        }
        Ok(Err(e @ Error::Db(_))) => internal_error(&e),
        Ok(Ok(Err(e))) => internal_error(&e),
        Err(e) => internal_error(&e),
    }
}

fn internal_error(e: &dyn std::error::Error) -> Response {
    eprintln!("GET /: {e}");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

async fn healthz(State(app): State<Arc<App>>) -> Response {
    let ping = tokio::task::spawn_blocking(move || app.store.ping());
    if matches!(ping.await, Ok(Ok(()))) {
        "ok".into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "db down\n").into_response()
    }
}
