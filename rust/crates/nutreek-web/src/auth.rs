//! The pages of who is not signed in: home, sign-in and registration (specs/auth.md), in `sso` the
//! sign-in with a provider, in `account`, `security` and `passkeys` the settings of the account, and in
//! `settings` the other ones and the You page. Their templates are those of the Go app, with its markup
//! and classes.

pub(crate) mod account;
pub(crate) mod household;
pub(crate) mod ingredients;
pub(crate) mod nutrition_plan;
pub(crate) mod passkeys;
pub(crate) mod profile;
pub(crate) mod quick;
pub(crate) mod recipes;
pub(crate) mod recovery;
pub(crate) mod second_step;
pub(crate) mod security;
pub(crate) mod settings;
pub(crate) mod shopping;
pub(crate) mod sso;
pub(crate) mod stats;
pub(crate) mod templates;
pub(crate) mod week;
pub(crate) mod weight;

use std::convert::Infallible;
use std::sync::Arc;
use std::time::{Duration, Instant};

use askama::Template;
use axum::extract::rejection::FormRejection;
use axum::extract::{FromRequestParts, OriginalUri, RawQuery, State};
use axum::http::header::RETRY_AFTER;
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::{Extension, Form};
use jiff::Timestamp;
use nutreek_domain::format::Lang;
use nutreek_domain::id::UserId;
use nutreek_domain::password::{self, BadLength};
use nutreek_domain::{i18n, mail};
use nutreek_store::login_failures::{self, Counter};
use nutreek_store::users::User;
use nutreek_store::{Connection, Error, What, Write, sessions, two_factor, users};

use crate::api::CurrentUser;
use crate::cookies::{Appearance, Fields};
use crate::devices::Devices;
use crate::escape::filters;
use crate::layers::{log_path, see_other, text};
use crate::log::{Level, log};
use crate::session::{self, Fresh, Session};
use crate::{App, Client, assets, cookies, csrf};
use second_step::{Code, Way};

type Shared = State<Arc<App>>;
/// `Err` is an answer too: the sign-in for a session that ended, or the page of a failure.
type Answer = Result<Response, Response>;
type Posted = Result<Form<Vec<(String, String)>>, FormRejection>;

/// What a page needs to know of a request.
pub(crate) struct Visit {
    user: Option<Arc<User>>,
    session: Option<Arc<str>>,
    csrf: csrf::Token,
    devices: Devices,
    lang: Lang,
    look: Appearance,
    path: String,
}

impl FromRequestParts<Arc<App>> for Visit {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &Arc<App>) -> Result<Self, Infallible> {
        let known = &parts.extensions;
        let user = known.get().map(|CurrentUser(user)| user.clone());
        let session = known.get().and_then(|Session(hash)| hash.clone());
        Ok(Self {
            lang: cookies::lang(user.as_deref(), &parts.headers),
            user,
            session,
            csrf: *known
                .get()
                .expect("the layer of the tokens is around every route"),
            devices: Devices::of(&parts.headers),
            look: Appearance::of(&parts.headers),
            // As typed: the routes are looked up without a slash at the end, and Go shows it.
            path: known
                .get()
                .map_or(&parts.uri, |OriginalUri(uri)| uri)
                .path()
                .to_owned(),
        })
    }
}

/// What the layout around a page shows.
pub(crate) struct Frame {
    pub lang: Lang,
    pub look: Appearance,
    pub csrf: String,
    pub path: String,
    /// A message for the next page only.
    pub flash: String,
    pub registration: bool,
    /// Of who is signed in, empty for nobody.
    pub name: String,
    pub keep_awake: bool,
    /// The guided tour starts: the first visit of the week by who did not dismiss it.
    pub tour: bool,
}

impl Frame {
    pub fn t(&self, key: &str) -> String {
        i18n::t(self.lang, key)
    }

    /// `t` with one placeholder.
    pub fn t1(&self, key: &str, name: &str, value: &str) -> String {
        i18n::fill(self.lang, key, &[(name, value)])
    }

    pub fn asset(&self, path: &str) -> String {
        format!("/static/{path}?v={}", self.build())
    }

    pub fn build(&self) -> &'static str {
        &assets::VERSION
    }

    /// The destination of the menu the page belongs to. Those of the other pages come with them.
    pub fn section(&self) -> &'static str {
        let mut parts = self.path.split('/').skip(1);
        match parts.next() {
            Some("") => "week",
            Some("shopping-list") => "shopping",
            Some(
                "recipes" | "ingredients" | "piano-nutrizionale" | "templates" | "nutrizionista",
            ) => "library",
            Some("stats") => "progress",
            Some("profile") if parts.next() == Some("peso") => "progress",
            Some("settings" | "tu" | "profile" | "onboarding") => "you",
            _ => "",
        }
    }

    /// The letter of the avatar.
    pub fn initial(&self) -> String {
        initial(&self.name)
    }
}

/// The first letter of a name, "?" for none.
pub(crate) fn initial(name: &str) -> String {
    let Some(first) = name.trim().chars().next() else {
        return "?".to_owned();
    };
    // Go maps one letter to one letter: "ß" stays, it does not become "SS".
    let mut upper = first.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(c), None) => c.to_string(),
        _ => first.to_string(),
    }
}

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    f: Frame,
}

#[derive(Template)]
#[template(path = "login.html")]
struct Login<'a> {
    f: Frame,
    error: String,
    email: &'a str,
    /// The label of the provider, when there is one.
    sso: Option<&'a str>,
    mail: bool,
    passkeys: bool,
}

#[derive(Template)]
#[template(path = "register.html")]
struct Register<'a> {
    f: Frame,
    error: String,
    email: &'a str,
    name: &'a str,
}

#[derive(Template)]
#[template(path = "error_500.html")]
struct ServerError {
    f: Frame,
}

#[derive(Template)]
#[template(path = "error_500_signed_in.html")]
struct ServerErrorSignedIn {
    f: Frame,
}

fn id(user: &User) -> Result<UserId, Error> {
    UserId::new(user.id).ok_or(Error::NotFound(What::User))
}

impl Visit {
    /// Runs `f`, which gets the row of the session too, only while the session stands and the password
    /// is the one it was let in with (DV-78).
    async fn act<T: Send + 'static>(
        &self,
        app: &App,
        user: &User,
        f: impl FnOnce(&Write<'_>, &str, UserId) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Response> {
        let done = self.try_act(app, user, f).await;
        self.stood(app, done).await
    }

    /// The same, for who does not answer with a page: `None` when the session does not stand.
    async fn try_act<T: Send + 'static>(
        &self,
        app: &App,
        user: &User,
        f: impl FnOnce(&Write<'_>, &str, UserId) -> Result<T, Error> + Send + 'static,
    ) -> Result<Option<T>, Error> {
        let Some(session) = self.session.clone() else {
            return Ok(None);
        };
        let (id, hash) = (id(user)?, user.password_hash.clone());
        let act = app.db.write(move |tx| {
            let still = sessions::still_in(tx, &session, id, &hash, Timestamp::now())?;
            still.then(|| f(tx, &session, id)).transpose()
        });
        act.await
    }

    /// The same for what only reads.
    async fn look<T: Send + 'static>(
        &self,
        app: &App,
        user: &User,
        f: impl FnOnce(&Connection, UserId) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Response> {
        let done = self.try_look(app, user, f).await;
        self.stood(app, done).await
    }

    /// As [`Self::try_act`].
    async fn try_look<T: Send + 'static>(
        &self,
        app: &App,
        user: &User,
        f: impl FnOnce(&Connection, UserId) -> Result<T, Error> + Send + 'static,
    ) -> Result<Option<T>, Error> {
        let Some(session) = self.session.clone() else {
            return Ok(None);
        };
        let (id, hash) = (id(user)?, user.password_hash.clone());
        let look = app.db.read(move |c| {
            let still = sessions::still_in(c, &session, id, &hash, Timestamp::now())?;
            still.then(|| f(c, id)).transpose()
        });
        look.await
    }

    async fn stood<T>(&self, app: &App, done: Result<Option<T>, Error>) -> Result<T, Response> {
        match done {
            Ok(Some(out)) => Ok(out),
            Ok(None) => Err(see_other("/login")),
            Err(e) => Err(self.failed(app, &e).await),
        }
    }

    async fn frame(&self, app: &App) -> Frame {
        let flash = match self.session.clone() {
            Some(row) => {
                let taken = app.db.write(move |tx| sessions::take(tx, &row, "flash"));
                taken.await.unwrap_or_else(|e| {
                    log(Level::Warn, "flash", &[("err", e.to_string().into())]);
                    None
                })
            }
            None => None,
        };
        Frame {
            flash: flash
                .map(|key| i18n::t(self.lang, &key))
                .unwrap_or_default(),
            ..self.fragment(app)
        }
    }

    /// The frame of a part of a page: it takes no message, which is for the next whole page.
    fn fragment(&self, app: &App) -> Frame {
        let user = self.user.as_ref();
        Frame {
            lang: self.lang,
            look: self.look,
            csrf: self.csrf.masked(),
            path: self.path.clone(),
            flash: String::new(),
            registration: !app.settings.registration_closed,
            name: user.map(|u| u.display_name.clone()).unwrap_or_default(),
            keep_awake: user.is_some_and(|u| u.keep_awake),
            tour: self.path == "/" && user.is_some_and(|u| u.tour_dismissed_at.is_none()),
        }
    }

    fn page(&self, status: StatusCode, page: &impl Template) -> Response {
        match page.render() {
            Ok(html) => (status, Html(html)).into_response(),
            Err(e) => self.plain_error(&e),
        }
    }

    fn plain_error(&self, e: &dyn std::fmt::Display) -> Response {
        log(Level::Error, "page", &[("err", e.to_string().into())]);
        let message = i18n::t(self.lang, "layout.error.plain");
        text(StatusCode::INTERNAL_SERVER_ERROR, &message)
    }

    /// The page of a failure. Too many writes or passwords waiting is one that passes (DV-42, DV-74).
    async fn failed(&self, app: &App, e: &Error) -> Response {
        let fields = [
            ("err", e.to_string().into()),
            ("path", log_path(&self.path).into()),
        ];
        log(Level::Error, "server error", &fields);
        let status = StatusCode::INTERNAL_SERVER_ERROR;
        let f = self.frame(app).await;
        let mut res = if self.user.is_some() {
            self.page(status, &ServerErrorSignedIn { f })
        } else {
            self.page(status, &ServerError { f })
        };
        if matches!(e, Error::Busy) {
            *res.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
            let wait = HeaderValue::from_static("5");
            res.headers_mut().insert(RETRY_AFTER, wait);
        }
        res
    }

    async fn login(&self, app: &App, status: StatusCode, error: &str, email: &str) -> Response {
        if self.user.is_some() {
            return not_built();
        }
        let page = Login {
            f: self.frame(app).await,
            error: self.error(error),
            email,
            sso: app.settings.oidc.as_ref().map(|p| &*p.config.name),
            mail: app.settings.mail.is_some(),
            passkeys: app.settings.passkeys.is_some(),
        };
        self.page(status, &page)
    }

    async fn register(&self, app: &App, error: &str, email: &str, name: &str) -> Response {
        if self.user.is_some() {
            return not_built();
        }
        let page = Register {
            f: self.frame(app).await,
            error: self.error(error),
            email,
            name,
        };
        let status = if error.is_empty() {
            StatusCode::OK
        } else {
            StatusCode::UNPROCESSABLE_ENTITY
        };
        self.page(status, &page)
    }

    fn error(&self, name: &str) -> String {
        if name.is_empty() {
            return String::new();
        }
        i18n::t(self.lang, &format!("auth.error.{name}"))
    }
}

/// These pages for who is signed in come with P11: Go draws its layout around them.
fn not_built() -> Response {
    text(StatusCode::NOT_IMPLEMENTED, "not built yet")
}

/// Never the email: only who asked and why the answer was no.
fn event(level: Level, what: &str, client: Client, why: &str) {
    let fields = [("ip", client.ip.to_string().into()), ("reason", why.into())];
    log(level, what, &fields);
}

/// `GET /`: the week of who is signed in.
pub(crate) async fn home(State(app): Shared, visit: Visit, RawQuery(query): RawQuery) -> Response {
    if let Some(user) = visit.user.clone() {
        let query = query.unwrap_or_default();
        let page = week::dashboard(&app, &user, &visit, &query).await;
        return page.unwrap_or_else(|refused| refused);
    }
    let page = Home {
        f: visit.frame(&app).await,
    };
    visit.page(StatusCode::OK, &page)
}

pub(crate) async fn login_form(State(app): Shared, visit: Visit) -> Response {
    if visit.user.is_some() {
        return see_other("/");
    }
    visit.login(&app, StatusCode::OK, "", "").await
}

pub(crate) async fn login(
    State(app): Shared,
    Extension(client): Extension<Client>,
    visit: Visit,
    form: Posted,
) -> Response {
    let too_many = async |why| {
        event(Level::Warn, "sign-in refused", client, why);
        let status = StatusCode::TOO_MANY_REQUESTS;
        visit.login(&app, status, "too_many_attempts", "").await
    };
    if !app.limits.login.allow(client.ip, Instant::now()) {
        drop(form);
        return too_many("too many from this address").await;
    }
    let fields = Fields::from(form);
    let email = fields.get("email").trim().to_owned();
    let given = fields.get("password").to_owned();
    // The list of a form can be far bigger than its body: not kept while waiting.
    drop(fields);

    match visit.typed(&app, email.clone(), given).await {
        Ok(Typed::Right(user, counter)) => match visit.enter(&app, user, counter, None).await {
            Ok(Some(res)) => res,
            Ok(None) => unreachable!("there is no link to refuse"),
            Err(e) => visit.failed(&app, &e).await,
        },
        Ok(Typed::Wrong | Typed::Nobody) => {
            let why = "wrong email or password";
            event(Level::Warn, "sign-in refused", client, why);
            let status = StatusCode::UNAUTHORIZED;
            visit
                .login(&app, status, "invalid_credentials", &email)
                .await
        }
        Ok(Typed::Wait) => too_many("too many wrong passwords for the account").await,
        Err(e) => visit.failed(&app, &e).await,
    }
}

/// Gives the browser the session of `user`, and makes it a known one.
fn signed_in(
    app: &App,
    visit: &Visit,
    fresh: &Fresh,
    user: &User,
    seconds: i64,
    to: &str,
) -> Response {
    log(Level::Info, "signed in", &[("user_id", user.id.into())]);
    let mut res = see_other(to);
    fresh.set(app, &mut res, seconds);
    let stamp = password::stamp(&user.password_hash);
    visit.devices.remember(app, &mut res, &user.email, &stamp);
    res
}

/// How the password typed for an email was.
enum Typed {
    /// With what counts the wrong ones.
    Right(Box<User>, Counter),
    Wrong,
    /// Nobody has the email: not to be told to who typed it.
    Nobody,
    /// Too many wrong ones before: it was not looked at.
    Wait,
}

impl Visit {
    /// Checks the password of the account of `email`, with the same work when there is none.
    async fn typed(&self, app: &App, email: String, given: String) -> Result<Typed, Error> {
        // Before the try is counted: one that is refused here was none.
        let turn = app.passwords.turn().await?;
        let found = if email.len() > mail::MAX_ADDRESS {
            None // nobody has it (DV-73): not worth a call to the database
        } else {
            let device = self.devices.find(&app.keys, &email, Timestamp::now());
            let find = app.db.write(move |tx| {
                let find = || match users::by_email(tx, &email) {
                    Err(Error::NotFound(What::User)) => Ok(None),
                    user => user.map(Some),
                };
                // A browser that signed in before has a count of its own. For every other one that of the
                // email comes first, and nothing is looked up when it has to wait.
                let known = match device {
                    Some(device) => find()?
                        .filter(|u| password::stamp(&u.password_hash) == device.stamp)
                        .map(|_| Counter::device(&device.id)),
                    None => None,
                };
                let counter = known.unwrap_or_else(|| Counter::email(&email));
                if !login_failures::begin(tx, &counter, Timestamp::now())? {
                    return Ok(None);
                }
                Ok(Some(find()?.map(|user| (user, counter))))
            });
            match find.await? {
                Some(found) => found,
                None => return Ok(Typed::Wait),
            }
        };
        let hash = found.as_ref().map(|(u, _)| u.password_hash.clone());
        let right = app.passwords.verify(turn, given, hash).await;
        let right = right.map_err(|_| Error::Invalid("password hash"))?;
        Ok(match found {
            Some((user, counter)) if right => Typed::Right(user.into(), counter),
            Some(_) => Typed::Wrong,
            None => Typed::Nobody,
        })
    }

    /// After the right password: signs in, or asks for the second step. `link` is made with the sign-in and
    /// not before: a linked identity gets in without the second step, so the password alone must not make
    /// one (DV-117). `None`: it cannot be made, and nobody is in. One that ended while the password was
    /// checked leads to the sign-in page.
    async fn enter(
        &self,
        app: &Arc<App>,
        user: Box<User>,
        counter: Counter,
        link: Option<sso::Link>,
    ) -> Result<Option<Response>, Error> {
        enum Done {
            Ended,
            Taken,
            In(Box<User>, i64),
            /// For the second step, with the code when it goes by email.
            Asked(Option<Option<Code>>, Box<User>, i64),
        }
        let fresh = app.keys.fresh();
        let (old, new) = (self.session.clone(), fresh.hash.clone());
        let site = app.clone();
        let done = app.db.write(move |tx| {
            login_failures::clear(tx, &counter)?;
            let id = id(&user)?;
            let (old, now) = (old.as_deref(), Timestamp::now());
            if let Some(link) = &link
                && !link.is_open(tx, old, now)?
            {
                return Ok(Done::Ended);
            }
            // It outlives the session, so not for a password that was changed while it was checked.
            let mut link = link;
            if link.is_some() && users::get(tx, id)?.password_hash != user.password_hash {
                link = None;
            }
            if let Some(link) = &link
                && !link.is_free(tx, id)?
            {
                return Ok(Done::Taken);
            }
            let stamp = password::stamp(&user.password_hash);
            let methods = two_factor::get(tx, id)?;
            if methods.is_on() {
                let seconds = sessions::ask_second_step(tx, old, &new, id, &stamp, now)?;
                if let Some(link) = &link {
                    sessions::put(tx, &new, second_step::LINK, &sso::to_text(link))?;
                }
                let by_email = Way::of(&site, &methods, "") == Way::Email;
                let code = by_email.then(|| Code::new(tx, id, &methods, now));
                return Ok(Done::Asked(code.transpose()?, user, seconds));
            }
            if let Some(link) = &link {
                link.make(tx, id)?;
            }
            let seconds = sessions::sign_in(tx, old, &new, id, &stamp, now)?;
            sessions::put(tx, &new, "flash", "auth.flash.logged_in")?;
            Ok(Done::In(user, seconds))
        });
        Ok(match done.await? {
            Done::Ended => Some(see_other("/login")),
            Done::Taken => None,
            Done::In(user, seconds) => Some(signed_in(app, self, &fresh, &user, seconds, "/")),
            // Nobody is in yet, and the browser does not become a known one.
            Done::Asked(code, user, seconds) => {
                let mut res = match code {
                    None => see_other("/login/2fa"),
                    Some(code) => match second_step::mail_code(app, &user, code).await {
                        true => see_other("/login/2fa?m=email"),
                        false => see_other("/login/2fa?m=email&sent=0"),
                    },
                };
                fresh.set(app, &mut res, seconds);
                Some(res)
            }
        })
    }
}

pub(crate) async fn register_form(State(app): Shared, visit: Visit) -> Response {
    if visit.user.is_some() {
        return see_other("/");
    }
    visit.register(&app, "", "", "").await
}

pub(crate) async fn register(State(app): Shared, visit: Visit, form: Posted) -> Response {
    let fields = Fields::from(form);
    let email = fields.get("email").trim().to_owned();
    let name = fields.get("display_name").trim().to_owned();
    let given = fields.get("password").to_owned();
    drop(fields); // as in `login`
    let error = if email.is_empty() || name.is_empty() || given.is_empty() {
        "fields_required"
    } else if !mail::is_address(&email) {
        "email_invalid"
    } else if name.chars().count() > 64 {
        "name_too_long"
    } else {
        match password::check(&given) {
            Err(BadLength::Short) => "password_short",
            Err(BadLength::Long) => "password_long",
            Ok(()) => "",
        }
    };
    if !error.is_empty() {
        return visit.register(&app, error, &email, &name).await;
    }

    let turn = match app.passwords.turn().await {
        Ok(turn) => turn,
        Err(e) => return visit.failed(&app, &e).await,
    };
    let hash = app.passwords.hash(turn, given).await;
    let fresh = app.keys.fresh();
    let (old, new) = (visit.session.clone(), fresh.hash.clone());
    let (address, called) = (email.clone(), name.clone());
    let stamp = password::stamp(&hash);
    let stamped = stamp.clone();
    let done = app.db.write(move |tx| {
        let id = users::create(tx, &address, &hash, &called)?;
        let seconds = sessions::sign_in(tx, old.as_deref(), &new, id, &stamped, Timestamp::now())?;
        Ok((id, seconds))
    });
    match done.await {
        Ok((id, seconds)) => {
            log(Level::Info, "registered", &[("user_id", id.get().into())]);
            let mut res = see_other("/onboarding");
            fresh.set(&app, &mut res, seconds);
            visit.devices.remember(&app, &mut res, &email, &stamp);
            res
        }
        Err(Error::Taken(What::Email)) => visit.register(&app, "email_taken", &email, &name).await,
        Err(e) => visit.failed(&app, &e).await,
    }
}

pub(crate) async fn logout(State(app): Shared, visit: Visit) -> Response {
    if let Some(row) = visit.session.clone() {
        let done = app.db.write(move |tx| sessions::delete(tx, &row)).await;
        if let Err(e) = done {
            return visit.failed(&app, &e).await;
        }
    }
    let mut res = see_other("/login");
    session::forget(&app, &mut res);
    res
}

#[cfg(test)]
mod tests;
