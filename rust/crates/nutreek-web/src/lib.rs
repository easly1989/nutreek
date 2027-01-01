//! The HTTP server: routes and their guards, what surrounds every request, the API for programs and
//! `/static`. Of the pages there are those before the sign-in and the settings of the account; the
//! others come with later phases. Until then their routes answer 501 behind the guards, and
//! [`skeleton`] shows the week of the walking skeleton (P04a). [`egress`] is the way out to other
//! machines: [`mail`] sends through it, and [`oidc`] asks the sign-in provider.
#![forbid(unsafe_code)]

mod api;
mod assets;
mod auth;
mod client;
mod cookies;
mod csrf;
mod devices;
pub mod egress;
pub mod escape;
mod layers;
pub mod log;
pub mod mail;
pub mod oidc;
mod page;
mod passwords;
mod pwa;
mod routes;
mod server;
mod session;

use std::sync::Arc;
use std::time::Duration;

use askama::Template;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::{Router, routing::get};
use jiff::ZonedDateTime;
use nutreek_domain::date::{monday_of, parse_day};
use nutreek_domain::id::UserId;
use nutreek_domain::sealed::SecretBox;
use nutreek_store::{Db, Error, Store};
use tokio::sync::Semaphore;

pub use auth::passkeys::Passkeys;
use client::Limiter;
pub use client::{Client, Proxies};
pub use layers::wrap;
use log::Level;
use mail::Mailer;
use oidc::Provider;
pub use routes::assemble;
pub use server::{Limits, serve};

/// The part of the configuration that requests need.
#[derive(Clone, Default)]
pub struct Settings {
    /// Cookies only over HTTPS.
    pub prod: bool,
    /// Set with `NUTREEK_BASE_URL`.
    pub passkeys: Option<Passkeys>,
    /// Without it there is no password recovery and no code by email.
    pub mail: Option<Arc<Mailer>>,
    /// The public address without a slash at the end, for the links in mails.
    pub base_url: String,
    /// The sign-in provider.
    pub oidc: Option<Arc<Provider>>,
    /// `NUTREEK_REGISTRATION_OPEN` is false: there is no `/register`.
    pub registration_closed: bool,
    /// `NUTREEK_SESSION_KEY`: missing only in dev.
    pub session_key: Option<Vec<u8>>,
    /// `NUTREEK_SECRET_KEY`: without it nobody can set up an authenticator app.
    pub secret: Option<SecretBox>,
    pub premium: bool,
    /// Nobody is the owner when it is empty.
    pub owner_email: String,
    /// The token routes of `/admin` are off when it is empty.
    pub admin_token: String,
    pub proxies: Proxies,
}

struct App {
    db: Db,
    settings: Settings,
    limits: Limiters,
    keys: session::Keys,
    passwords: passwords::Passwords,
    /// The mails, and the checks of the mail server, that go on after an answer: 8 at once.
    mails: Arc<Semaphore>,
    /// The imports of a week: one at once.
    imports: Arc<Semaphore>,
    /// Who has one under way.
    importing: auth::week::files::Importing,
    /// The items the queue of the shopping list has added.
    added: auth::shopping::Added,
}

/// Tries in a minute, of an address but for the last three.
struct Limiters {
    login: Limiter,
    register: Limiter,
    forgot: Limiter,
    search: Limiter,
    admin: Limiter,
    oidc: Limiter,
    /// Codes of the second step.
    second_step: Limiter,
    /// Both halves of a sign-in with a passkey.
    passkey: Limiter,
    /// Passwords asked again from who is signed in, right or wrong (DV-81): by session and by the id
    /// of the account.
    session_password: Limiter<Option<Arc<str>>>,
    account_password: Limiter<i64>,
    /// By the email typed.
    forgot_email: Limiter<String>,
}

impl App {
    fn new(db: Db, settings: Settings) -> Self {
        const MINUTE: Duration = Duration::from_secs(60);
        let limiter = |max| Limiter::new(max, MINUTE);
        Self {
            db,
            limits: Limiters {
                login: limiter(5),
                register: limiter(5),
                forgot: limiter(5),
                search: limiter(60),
                admin: limiter(30),
                oidc: limiter(20),
                second_step: limiter(10),
                passkey: limiter(20),
                session_password: Limiter::new(5, MINUTE),
                account_password: Limiter::new(20, MINUTE),
                forgot_email: Limiter::new(1, MINUTE),
            },
            keys: session::Keys::new(settings.session_key.as_deref()),
            passwords: passwords::Passwords::new(),
            mails: Arc::new(Semaphore::new(8)),
            imports: Arc::new(Semaphore::new(1)),
            importing: Default::default(),
            added: Default::default(),
            settings,
        }
    }
}

pub fn router(db: Db, settings: Settings) -> Router {
    let app = Arc::new(App::new(db, settings));
    layers::wrap(routes::router(&app), &app.settings.proxies)
}

struct Skeleton {
    store: Store,
    user_id: UserId,
}

/// The Today page of one user, for whoever asks: there is no sign-in. Only for `rust/compare.py`, on
/// a database opened read only.
pub fn skeleton(store: Store, user_id: UserId, proxies: &Proxies) -> Router {
    let routes = Router::new()
        .route("/", get(today))
        .route("/healthz", get(healthz))
        .route("/static/{*path}", get(assets::serve))
        .fallback(async || layers::not_found())
        .with_state(Arc::new(Skeleton { store, user_id }));
    layers::wrap(routes, proxies)
}

/// `?start=` is any day of the week to show, `?day=` the day to open; both default to today.
async fn today(
    State(app): State<Arc<Skeleton>>,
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
    let start = get("start").and_then(|s| parse_day(s.trim()));
    let start = start.unwrap_or(today);
    let monday = monday_of(start);
    let open = get("day").and_then(parse_day);

    let html = tokio::task::spawn_blocking(move || {
        let week = app.store.week(app.user_id, monday)?;
        Ok(page::Today::new(week, monday, today, open).render())
    });
    match html.await {
        Ok(Ok(Ok(html))) => Html(html).into_response(),
        Ok(Err(Error::NotInTheSkeleton(what))) => {
            (StatusCode::NOT_IMPLEMENTED, what).into_response()
        }
        Ok(Err(e)) => internal_error(&e),
        Ok(Ok(Err(e))) => internal_error(&e),
        Err(e) => internal_error(&e),
    }
}

fn internal_error(e: &dyn std::error::Error) -> Response {
    log::log(Level::Error, "today", &[("err", e.to_string().into())]);
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

async fn healthz(State(app): State<Arc<Skeleton>>) -> Response {
    let ping = tokio::task::spawn_blocking(move || app.store.ping());
    if matches!(ping.await, Ok(Ok(()))) {
        "ok".into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "db down\n").into_response()
    }
}
