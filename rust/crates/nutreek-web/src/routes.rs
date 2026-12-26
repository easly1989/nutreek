//! Which guards stand before each route, and what answers.

mod table;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::{ACCEPT, HeaderValue};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, MethodRouter, on};
use jiff::Timestamp;
use nutreek_domain::i18n::t;
use nutreek_domain::id::UserId;
use nutreek_domain::premium;
use nutreek_store::users::User;
use nutreek_store::{Error, Result, What, api_tokens, instance, subscriptions, users};
use sha2::{Digest, Sha256};

use crate::api::{self, CurrentUser};
use crate::layers::{bearer, not_found, see_other, text};
use crate::log::{Level, log};
use crate::{App, Client, Settings, cookies, csrf, session};
use table::{API, ROUTES};

/// What a request must pass before a handler runs. The names are those of `contract/routes.tsv`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Guard {
    /// Somebody is signed in.
    Auth,
    /// The owner of the instance. Others get a 404: the page is not theirs to know of.
    Owner,
    Coach,
    ApiToken,
    AdminToken,
    Feature(&'static str),
    Limit(Limit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Limit {
    Register,
    Search,
    Admin,
    /// With the provider.
    SignIn,
}

/// The setting a route exists with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Needs {
    Always,
    BaseUrl,
    Mail,
    Oidc,
    Registration,
}

impl Needs {
    fn met(self, settings: &Settings) -> bool {
        match self {
            Self::Always => true,
            Self::BaseUrl => settings.passkeys.is_some(),
            Self::Mail => settings.mail.is_some(),
            Self::Oidc => settings.oidc.is_some(),
            Self::Registration => !settings.registration_closed,
        }
    }
}

type Shared = Arc<App>;
/// Makes the handler of a route for its method.
type Build = fn(MethodFilter) -> MethodRouter<Shared>;

/// A route whose handler comes with a later phase, behind its guards already.
fn pending(method: MethodFilter) -> MethodRouter<Shared> {
    on(method, async || {
        text(StatusCode::NOT_IMPLEMENTED, "not built yet")
    })
}

/// All the routes `app` has with its settings, without the layers of [`crate::layers::wrap`].
pub(crate) fn router(app: &Shared) -> Router {
    let routes = ROUTES.iter().filter(|r| r.3.met(&app.settings));
    let guards = |list: &'static [Guard]| from_fn_with_state((app.clone(), list), guarded);
    let build = |method: &str, path: &str, pattern: &str| {
        let row = ROUTES.iter().find(|r| (r.0, r.1) == (method, pattern));
        let &(_, _, list, _, build) = row.expect("a route of the table");
        let filter = filter(method);
        let route = if names_a_parameter(path, pattern) {
            // The six parameters are ids: a word is none.
            on(filter, async || not_found())
        } else {
            build(filter)
        };
        match list {
            [] | [Guard::ApiToken, ..] => route,
            list => route.route_layer(guards(list)),
        }
    };
    let routes = routes.map(|r| (r.0, r.1));
    assemble(routes, build, |api| api.layer(guards(API)))
        .fallback(async || not_found())
        // Inside the session: who is signed in may send a file.
        .layer(from_fn_with_state(app.clone(), csrf::check))
        .layer(from_fn_with_state(app.clone(), session::load))
        .with_state(app.clone())
}

fn filter(method: &str) -> MethodFilter {
    match method {
        "GET" => MethodFilter::GET,
        // Only static files take any method, and their builder does not look here.
        "POST" | "*" => MethodFilter::POST,
        _ => unreachable!("a method that is not in the table"),
    }
}

/// `path` is a named one that the pattern takes as its parameter.
fn names_a_parameter(path: &str, pattern: &str) -> bool {
    let mut parts = path.split('/').zip(pattern.split('/'));
    parts.any(|(name, p)| p.starts_with('{') && !p.contains(':') && !name.starts_with('{'))
}

/// Mounts routes written as in chi: `build` gets the method, the path and the pattern. `guard`
/// goes around all of `/api/v1`, addresses that do not exist included.
pub fn assemble<'a, S: Clone + Send + Sync + 'static>(
    routes: impl IntoIterator<Item = (&'a str, &'a str)>,
    build: impl Fn(&str, &str, &str) -> MethodRouter<S>,
    guard: impl FnOnce(Router<S>) -> Router<S>,
) -> Router<S> {
    let mut paths: BTreeMap<String, BTreeMap<&str, &str>> = BTreeMap::new();
    for (method, pattern) in routes {
        // axum has no regular expressions: the only one in the app is a list of names.
        let expanded = match pattern.split_once("{section:(") {
            Some((before, names)) => {
                let names = names.trim_end_matches(")}").split('|');
                names.map(|name| format!("{before}{name}")).collect()
            }
            None => vec![pattern.replace('*', "{*path}")],
        };
        for path in expanded {
            paths.entry(path).or_default().insert(method, pattern);
        }
    }
    // chi tries `/recipes/{id}` when `/recipes/new` lacks the method; axum answers 405.
    let all = paths.clone();
    for (path, methods) in &mut paths {
        for (general, more) in &all {
            if general != path && covers(general, path) {
                for (method, pattern) in more {
                    methods.entry(method).or_insert(pattern);
                }
            }
        }
    }

    let (mut pages, mut api) = (Router::new(), Router::new());
    for (path, methods) in &paths {
        let mut route = MethodRouter::new();
        for (method, pattern) in methods {
            route = route.merge(build(method, path, pattern));
        }
        match path.strip_prefix("/api/v1") {
            Some(rest) => api = api.route(rest, route),
            None => pages = pages.route(path, route),
        }
    }
    // The fallback of `nest` has to be set again for the guard to cover it.
    pages.nest("/api/v1", guard(api.fallback(async || not_found())))
}

/// Whether `general` has a parameter where `path` has a name, and is otherwise the same.
fn covers(general: &str, path: &str) -> bool {
    general.split('/').count() == path.split('/').count()
        && general
            .split('/')
            .zip(path.split('/'))
            .all(|(g, p)| g == p || (g.starts_with('{') && !g.starts_with("{*")))
}

/// Runs the guards from the left; the first that refuses answers.
async fn guarded(
    State((app, guards)): State<(Shared, &'static [Guard])>,
    mut req: Request,
    next: Next,
) -> Response {
    for guard in guards {
        if let Err(refusal) = check(*guard, &app, &mut req).await {
            return refusal;
        }
    }
    next.run(req).await
}

async fn check(guard: Guard, app: &App, req: &mut Request) -> Result<(), Response> {
    let user = req.extensions().get::<CurrentUser>();
    let user = user.map(|CurrentUser(user)| user.clone());
    let allowed = |yes: bool| if yes { Ok(()) } else { Err(not_found()) };
    match guard {
        Guard::Auth if user.is_none() => Err(see_other("/login")),
        Guard::Auth => Ok(()),
        Guard::Owner => allowed(user.is_some_and(|u| is_owner(app, &u))),
        Guard::Coach => allowed(user.is_some_and(|u| u.is_coach)),
        Guard::AdminToken => admin_token(&app.settings.admin_token, req.headers()),
        Guard::Limit(limit) => {
            let limiter = match limit {
                Limit::Register => &app.limits.register,
                Limit::Search => &app.limits.search,
                Limit::Admin => &app.limits.admin,
                Limit::SignIn => &app.limits.oidc,
            };
            let client = req.extensions().get::<Client>();
            if client.is_some_and(|c| limiter.allow(c.ip, Instant::now())) {
                return Ok(());
            }
            let message = t(
                cookies::lang(user.as_deref(), req.headers()),
                "auth.error.too_many_requests",
            );
            Err(text(StatusCode::TOO_MANY_REQUESTS, &message))
        }
        Guard::Feature(key) => {
            if has_feature(app, user.as_deref(), key).await {
                return Ok(());
            }
            Err(no_feature(key, req.headers()))
        }
        Guard::ApiToken => {
            let user = api_token(app, req.headers()).await?;
            req.extensions_mut().insert(CurrentUser(Arc::new(user)));
            Ok(())
        }
    }
}

pub(crate) fn is_owner(app: &App, user: &User) -> bool {
    premium::is_owner(&user.email, &app.settings.owner_email)
}

/// The digests are compared: how long that takes says nothing of the token.
fn admin_token(expected: &str, headers: &HeaderMap) -> Result<(), Response> {
    let expected = expected.trim();
    if expected.is_empty() {
        return Err(not_found());
    }
    let got = headers
        .get("x-admin-token")
        .map_or(&b""[..], |v| v.as_bytes());
    if Sha256::digest(got.trim_ascii()) == Sha256::digest(expected) {
        return Ok(());
    }
    Err(text(StatusCode::FORBIDDEN, "invalid admin token"))
}

async fn api_token(app: &App, headers: &HeaderMap) -> Result<User, Response> {
    let unauthorized = |message| api::error(StatusCode::UNAUTHORIZED, message);
    let token = bearer(headers).ok_or_else(|| unauthorized("missing token"))?;
    let token: Arc<str> = token.into();
    let find = token.clone();
    let user = app
        .db
        .read(move |c| api_tokens::authenticate(c, &find))
        .await;
    let user = user.map_err(|e| match e {
        Error::NotFound(What::ApiToken) => unauthorized("invalid token"),
        e => api::failed(&e, "internal error"),
    })?;
    // The request goes on when this fails.
    let _ = app.db.write(move |tx| api_tokens::touch(tx, &token)).await;
    let user = app.db.read(move |c| users::get(c, user)).await;
    user.map_err(|e| api::failed(&e, "internal error"))
}

/// Closed when the database does not answer (OQ-19; Go opens).
pub(crate) async fn has_feature(app: &App, user: Option<&User>, key: &'static str) -> bool {
    if !app.settings.premium || user.is_some_and(|u| is_owner(app, u)) {
        return true;
    }
    let id = user.and_then(|u| UserId::new(u.id));
    let found = app.db.read(move |c| {
        let features = instance::features(c)?;
        let feature = features.iter().find(|f| f.key == key);
        let feature = feature.map(|f| premium::Feature {
            enabled: f.enabled,
            premium: f.is_premium,
        });
        let active = id.map(|id| {
            let subscription = subscriptions::get(c, id)?;
            Ok::<_, Error>(subscription.is_some_and(|s| s.is_active(Timestamp::now())))
        });
        Ok((feature, active.transpose()?))
    });
    match found.await {
        Ok((feature, active)) => premium::has_feature(true, false, Ok(feature), active.map(Ok)),
        Err(e) => {
            let fields = [("feature", key.into()), ("err", e.to_string().into())];
            log(Level::Error, "feature closed", &fields);
            false
        }
    }
}

/// To the page that says how to get it, or an error for a program.
fn no_feature(key: &str, headers: &HeaderMap) -> Response {
    let page = format!("/upgrade?da={key}");
    if headers.get("hx-request").is_some_and(|v| v == "true") {
        let page = HeaderValue::from_str(&page).expect("a key of the table");
        return (StatusCode::FORBIDDEN, [("hx-redirect", page)]).into_response();
    }
    let accept = headers.get(ACCEPT).and_then(|v| v.to_str().ok());
    if accept.is_some_and(|a| a.contains("text/html")) {
        return see_other(&page);
    }
    api::error(StatusCode::FORBIDDEN, "feature not available on your plan")
}

/// Also `/readyz` (DV-41): the server answers only after the migrations and the start of the jobs.
async fn healthz(State(app): State<Shared>) -> Response {
    match app.db.read(|c| instance::setting(c, "")).await {
        Ok(_) => "ok".into_response(),
        Err(_) => text(StatusCode::SERVICE_UNAVAILABLE, "db down"),
    }
}

#[cfg(test)]
mod tests;
