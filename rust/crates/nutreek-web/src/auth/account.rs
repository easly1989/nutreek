//! The settings of the account (specs/auth.md, sections 12 and 13): its password, the tokens for the
//! API and its end.

use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Query};
use axum::http::Uri;
use axum::http::header::CACHE_CONTROL;
use jiff::tz::TimeZone;
use nutreek_domain::date;
use nutreek_domain::id::UserId;
use nutreek_store::api_tokens::{self, ApiToken};

use super::*;
use crate::layers::not_found;
use crate::routes::has_feature;
use crate::session::random;

pub(super) type Me = Extension<CurrentUser>;

/// What the page says besides the settings. The errors are keys of the translations.
#[derive(Default)]
struct Say {
    password_changed: bool,
    password_error: &'static str,
    delete_error: &'static str,
    token_error: &'static str,
    /// Shown this once.
    new_token: String,
}

#[derive(Template)]
#[template(path = "settings_account.html")]
struct Account<'a> {
    f: Frame,
    email: &'a str,
    say: Say,
    tokens: Vec<ApiToken>,
    api_access: bool,
}

impl Account<'_> {
    /// "12 ottobre", in UTC as in Go.
    fn day(&self, at: &Timestamp) -> String {
        let day = TimeZone::UTC.to_datetime(*at).date();
        format!("{} {}", day.day(), date::month(self.f.lang, day))
    }
}

/// Why a password asked again was not taken.
pub(super) enum Refused {
    TooMany,
    Wrong,
    Failed(Error),
}

const TOO_MANY: &str = "auth.error.too_many_attempts";
const NOT_A_HASH: Error = Error::Invalid("password hash");

pub(super) fn id(user: &User) -> Result<UserId, Error> {
    UserId::new(user.id).ok_or(Error::NotFound(What::User))
}

/// Asks who is signed in for the password again: a stolen session must not guess it freely. Right and
/// wrong tries count, and those that the session may not make do not count for the account.
pub(super) async fn confirm(
    app: &App,
    visit: &Visit,
    user: &User,
    given: String,
) -> Result<(), Refused> {
    let (limits, now) = (&app.limits, Instant::now());
    if !limits.session_password.count(visit.session.clone(), now)
        || !limits.account_password.count(user.id, now)
    {
        let fields = [("user_id", user.id.into())];
        log(Level::Warn, "too many passwords asked again", &fields);
        return Err(Refused::TooMany);
    }
    let turn = app.passwords.turn().await.map_err(Refused::Failed)?;
    let hash = Some(user.password_hash.clone());
    match app.passwords.verify(turn, given, hash).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(Refused::Wrong),
        Err(_) => Err(Refused::Failed(NOT_A_HASH)),
    }
}

impl Visit {
    async fn account(&self, app: &App, user: &User, status: StatusCode, say: Say) -> Response {
        let Some(session) = self.session.clone() else {
            return see_other("/login");
        };
        let list = async {
            let (id, hash) = (id(user)?, user.password_hash.clone());
            let list = app.db.read(move |c| {
                let still = sessions::still_in(c, &session, id, &hash, Timestamp::now())?;
                still.then(|| api_tokens::list(c, id)).transpose()
            });
            list.await
        };
        let tokens = match list.await {
            Ok(Some(tokens)) => tokens,
            Ok(None) => return see_other("/login"),
            Err(e) => return self.failed(app, &e).await,
        };
        let page = Account {
            f: self.frame(app).await,
            email: &user.email,
            say,
            tokens,
            api_access: has_feature(app, Some(user), "api_access").await,
        };
        self.page(status, &page)
    }
}

/// `GET /settings/{section}`: the other sections come with P11.
pub(crate) async fn page(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    Query(query): Query<Vec<(String, String)>>,
    uri: Uri,
    visit: Visit,
) -> Response {
    // Not the path of `visit`, which may end with a slash.
    match uri.path() {
        "/settings/account" => {}
        "/settings/sicurezza" => return security::page(&app, &user, &visit).await,
        _ => return not_built(),
    }
    let ok = query.iter().find(|(name, _)| name == "ok");
    let say = Say {
        password_changed: ok.is_some_and(|(_, what)| what == "password"),
        ..Say::default()
    };
    visit.account(&app, &user, StatusCode::OK, say).await
}

pub(crate) async fn change_password(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    form: Posted,
) -> Response {
    let fields = Fields::from(form);
    let [current, new, again] =
        ["current_password", "new_password", "confirm_password"].map(|n| fields.get(n).to_owned());
    drop(fields); // as in `login`
    let refuse = async |status, password_error| {
        let say = Say {
            password_error,
            ..Say::default()
        };
        visit.account(&app, &user, status, say).await
    };
    const WRONG: &str = "settings.password.err_current";
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    match confirm(&app, &visit, &user, current).await {
        Ok(()) => {}
        Err(Refused::TooMany) => return refuse(StatusCode::TOO_MANY_REQUESTS, TOO_MANY).await,
        Err(Refused::Wrong) => return refuse(unprocessable, WRONG).await,
        Err(Refused::Failed(e)) => return visit.failed(&app, &e).await,
    }
    let error = match password::check(&new) {
        Err(BadLength::Short) => "settings.password.err_short",
        _ if new != again => "settings.password.err_mismatch",
        Err(BadLength::Long) => "auth.error.password_long",
        Ok(()) => "",
    };
    if !error.is_empty() {
        return refuse(unprocessable, error).await;
    }

    let turn = match app.passwords.turn().await {
        Ok(turn) => turn,
        Err(e) => return visit.failed(&app, &e).await,
    };
    let hash = app.passwords.hash(turn, new).await;
    let stamp = password::stamp(&hash);
    // A copy of the old cookie ends with the other sessions (DV-79).
    let fresh = app.keys.fresh();
    let Some(old) = visit.session.clone() else {
        return see_other("/login");
    };
    let session = fresh.hash.clone();
    let stamped = stamp.clone();
    let done = async {
        let (id, verified) = (id(&user)?, user.password_hash.clone());
        let change = app.db.write(move |tx| {
            let now = Timestamp::now();
            if !sessions::still_in(tx, &old, id, &verified, now)? {
                return Ok(None);
            }
            users::set_password(tx, id, &hash)?;
            sessions::sign_in(tx, Some(&old), &session, id, &stamped, now).map(Some)
        });
        change.await
    };
    match done.await {
        Ok(Some(seconds)) => {
            log(
                Level::Info,
                "password changed",
                &[("user_id", user.id.into())],
            );
            let mut res = see_other("/settings/account?ok=password");
            fresh.set(&app, &mut res, seconds);
            visit.devices.remember(&app, &mut res, &user.email, &stamp);
            res
        }
        Ok(None) => see_other("/login"),
        Err(e) => visit.failed(&app, &e).await,
    }
}

pub(crate) async fn delete(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    form: Posted,
) -> Response {
    let fields = Fields::from(form);
    let given = fields.get("password").to_owned();
    drop(fields); // as in `login`
    let refuse = async |status, delete_error| {
        let say = Say {
            delete_error,
            ..Say::default()
        };
        visit.account(&app, &user, status, say).await
    };
    const WRONG: &str = "settings.delete.err_password";
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    match confirm(&app, &visit, &user, given).await {
        Ok(()) => {}
        Err(Refused::TooMany) => return refuse(StatusCode::TOO_MANY_REQUESTS, TOO_MANY).await,
        // A stored text that is no hash too, as in Go.
        Err(Refused::Wrong | Refused::Failed(Error::Invalid(_))) => {
            return refuse(unprocessable, WRONG).await;
        }
        Err(Refused::Failed(e)) => return visit.failed(&app, &e).await,
    }
    let Some(session) = visit.session.clone() else {
        return see_other("/login");
    };
    let done = async {
        let (id, verified) = (id(&user)?, user.password_hash.clone());
        let delete = app.db.write(move |tx| {
            let now = Timestamp::now();
            let still = sessions::still_in(tx, &session, id, &verified, now)?;
            if still {
                users::delete(tx, id)?; // with its sessions
            }
            Ok(still)
        });
        delete.await
    };
    match done.await {
        Ok(true) => {
            log(
                Level::Info,
                "account deleted",
                &[("user_id", user.id.into())],
            );
            let mut res = see_other("/");
            session::forget(&app, &mut res);
            res
        }
        Ok(false) => see_other("/login"),
        Err(e) => visit.failed(&app, &e).await,
    }
}

pub(crate) async fn create_token(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    form: Posted,
) -> Response {
    let fields = Fields::from(form);
    let name = fields.get("name").to_owned();
    drop(fields); // as in `login`
    if name.is_empty() || name.chars().count() > 100 {
        return see_other("/settings/account");
    }
    let Some(session) = visit.session.clone() else {
        return see_other("/login");
    };
    let made = async {
        let (id, hash) = (id(&user)?, user.password_hash.clone());
        let create = app.db.write(move |tx| {
            if !sessions::still_in(tx, &session, id, &hash, Timestamp::now())? {
                return Ok(None);
            }
            api_tokens::create(tx, id, &name, random()).map(Some)
        });
        create.await
    };
    let new_token = match made.await {
        Ok(Some(token)) => token,
        Ok(None) => return see_other("/login"),
        Err(Error::TooMany(_)) => {
            let say = Say {
                token_error: "settings.tokens.limit",
                ..Say::default()
            };
            let status = StatusCode::UNPROCESSABLE_ENTITY;
            return visit.account(&app, &user, status, say).await;
        }
        Err(e) => return visit.failed(&app, &e).await,
    };
    let say = Say {
        new_token,
        ..Say::default()
    };
    let mut res = visit.account(&app, &user, StatusCode::OK, say).await;
    let secret = HeaderValue::from_static("no-store");
    res.headers_mut().insert(CACHE_CONTROL, secret);
    res
}

pub(crate) async fn revoke_token(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    token: Result<Path<i64>, PathRejection>,
    visit: Visit,
) -> Response {
    let Ok(Path(token)) = token else {
        return not_found();
    };
    let Some(session) = visit.session.clone() else {
        return see_other("/login");
    };
    let done = async {
        let (id, hash) = (id(&user)?, user.password_hash.clone());
        let revoke = app.db.write(move |tx| {
            let still = sessions::still_in(tx, &session, id, &hash, Timestamp::now())?;
            if still {
                api_tokens::revoke(tx, id, token)?;
            }
            Ok(still)
        });
        revoke.await
    };
    match done.await {
        Ok(false) => see_other("/login"),
        // Not there, or of somebody else: nothing says which.
        Ok(true) | Err(Error::NotFound(What::ApiToken)) => see_other("/settings/account"),
        Err(e) => visit.failed(&app, &e).await,
    }
}
