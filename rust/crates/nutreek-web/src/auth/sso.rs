//! Sign-in through the provider of `NUTREEK_OIDC_ISSUER` (specs/auth.md, section 10). Who the provider
//! names is found by that identity, never by email; an account with the same email gets the identity only
//! once its password is given, and the code of its second step when it has one.

use axum::extract::Query;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use nutreek_store::identities;
use serde::{Deserialize, Serialize};

use super::recovery::hash;
use super::*;
use crate::oidc::{Identity, Provider, Trip};
use crate::session::random;

/// Where a session keeps what is pending: one made for it, of nobody and of 10 minutes (DV-99). Somebody
/// else may have put the one before into this browser.
const KEY: &str = "sso";

#[derive(Serialize, Deserialize)]
enum Pending {
    /// The browser is at the provider. `after` is the session that this one took the place of: a second
    /// click on the button still comes with that (`sessions::end_trip_after`). `begun` is when the click
    /// came, in microseconds: the later one counts, whichever the provider answers first.
    Trip {
        trip: Trip,
        after: Option<String>,
        begun: i64,
    },
    Link(Link),
}

/// An identity to link to the account with that email, once somebody proves that it is theirs: the
/// registration does not verify emails, so anybody may have made it.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Link {
    email: String,
    issuer: String,
    subject: String,
}

impl Link {
    /// Whether it still waits in `session`: the person may have ended it in another tab.
    pub fn is_open(
        &self,
        c: &Connection,
        session: Option<&str>,
        now: Timestamp,
    ) -> Result<bool, Error> {
        if !stands(c, session, now)? {
            return Ok(false);
        }
        let waits = sessions::peek(c, session.unwrap_or_default(), KEY)?;
        Ok(waits == Some(to_text(&Pending::Link(self.clone()))))
    }

    /// Whether it can still be made: not when the account or the identity has another one.
    pub fn is_free(&self, c: &Connection, user: UserId) -> Result<bool, Error> {
        identities::is_free(c, user, &self.issuer, &self.subject)
    }

    pub fn make(&self, tx: &Write<'_>, user: UserId) -> Result<(), Error> {
        identities::link(tx, user, &self.issuer, &self.subject)
    }
}

#[derive(Template)]
#[template(path = "sso_link.html")]
struct LinkPage {
    f: Frame,
    error: String,
    subtitle: String,
    /// Which link the form is for, see [`mark`].
    mark: String,
}

/// Names a link in its form: with another one opened in the same browser meanwhile, the password that was
/// meant for the first is not tried on it. Each has a session of its own.
fn mark(visit: &Visit) -> String {
    hash(visit.session.as_deref().unwrap_or_default())
}

fn provider(app: &App) -> &Provider {
    app.settings.oidc.as_ref().expect("Needs::Oidc")
}

pub(super) fn to_text(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("fields of text")
}

/// Puts `pending` in a new session of nobody, and gives the seconds it lasts.
fn keep(
    tx: &Write<'_>,
    old: Option<&str>,
    new: &str,
    pending: &Pending,
) -> Result<Option<i64>, Error> {
    if let Some(old) = old {
        sessions::delete(tx, old)?; // nothing in it goes on
    }
    let seconds = sessions::open(tx, None, new, Timestamp::now())?;
    sessions::put(tx, new, KEY, &to_text(pending))?;
    Ok(seconds)
}

/// Whether the session that a request came with is still there: a sign-out or a sign-in in another tab
/// ends it while the provider or the password takes its time, and what was begun in it (DV-118).
fn stands(c: &Connection, session: Option<&str>, now: Timestamp) -> Result<bool, Error> {
    Ok(match session {
        Some(session) => sessions::get(c, session, now)?.is_some(),
        None => false,
    })
}

impl Visit {
    /// What is pending. It is used up by this.
    async fn take_pending(&self, app: &App) -> Result<Option<Pending>, Error> {
        let Some(session) = self.session.clone() else {
            return Ok(None);
        };
        let take = app.db.write(move |tx| sessions::take(tx, &session, KEY));
        let text = take.await?.unwrap_or_default();
        Ok(serde_json::from_str(&text).ok())
    }

    async fn link(&self, app: &App) -> Result<Option<Link>, Error> {
        let Some(session) = self.session.clone() else {
            return Ok(None);
        };
        let peek = app.db.read(move |c| sessions::peek(c, &session, KEY));
        let text = peek.await?.unwrap_or_default();
        Ok(match serde_json::from_str(&text) {
            Ok(Pending::Link(link)) => Some(link),
            _ => None,
        })
    }

    async fn sso_refused(&self, app: &App, client: Client, error: &str, why: &str) -> Response {
        event(Level::Warn, "sso refused", client, why);
        self.login(app, StatusCode::UNAUTHORIZED, error, "").await
    }

    async fn link_page(&self, app: &App, status: StatusCode, error: &str, link: &Link) -> Response {
        let of = [
            ("Email", &*link.email),
            ("Name", &*provider(app).config.name),
        ];
        let page = LinkPage {
            f: self.frame(app).await,
            error: self.error(error),
            subtitle: i18n::fill(self.lang, "auth.link.subtitle", &of),
            mark: mark(self),
        };
        self.page(status, &page)
    }
}

/// `GET /auth/oidc/start`: to the provider.
pub(crate) async fn start(
    State(app): Shared,
    Extension(client): Extension<Client>,
    visit: Visit,
) -> Response {
    let begun = Timestamp::now().as_microsecond();
    if visit.user.is_some() {
        return see_other("/");
    }
    // A link left open by an earlier trip ends also when this one does not begin.
    if let Err(e) = visit.take_pending(&app).await {
        return visit.failed(&app, &e).await;
    }
    let (url, trip) = match provider(&app).start().await {
        Ok(begun) => begun,
        Err(e) => {
            let why = format!("start: {e}");
            return visit.sso_refused(&app, client, "sso_failed", &why).await;
        }
    };
    let fresh = app.keys.fresh();
    let (old, new) = (visit.session.clone(), fresh.hash.clone());
    let kept = app.db.write(move |tx| {
        let old = old.as_deref();
        // Signed in meanwhile in another tab, or a later click was faster: that cookie stays.
        if let Some(old) = old
            && !stands(tx, Some(old), Timestamp::now())?
            && !sessions::end_trip_after(tx, old, begun)?
        {
            return Ok(None);
        }
        let after = old.map(str::to_owned);
        let trip = Pending::Trip { trip, after, begun };
        keep(tx, old, &new, &trip).map(Some)
    });
    match kept.await {
        Ok(None) => see_other("/login"),
        Ok(Some(seconds)) => {
            let mut res = see_other(&url);
            fresh.set(&app, &mut res, seconds.unwrap_or_default());
            res
        }
        Err(e) => visit.failed(&app, &e).await,
    }
}

/// What an identity leads to.
enum Known {
    In(Box<User>, i64),
    /// Its email has an account: the seconds of the session that asks for the password.
    Asked(Option<i64>),
    Nobody(Identity),
    /// The trip was ended meanwhile.
    Ended,
}

/// `GET /auth/oidc/callback`: the provider sends the browser back, to the session that went there.
pub(crate) async fn callback(
    State(app): Shared,
    Extension(client): Extension<Client>,
    Query(query): Query<Vec<(String, String)>>,
    visit: Visit,
) -> Response {
    if visit.user.is_some() {
        return see_other("/"); // the sign-in ended the trip
    }
    let get = |name| query.iter().find(|(n, _)| n == name);
    let get = |name| get(name).map_or("", |(_, value)| value);
    let trip = match visit.take_pending(&app).await {
        Ok(Some(Pending::Trip { trip, .. })) => Some(trip),
        Ok(_) => None,
        Err(e) => return visit.failed(&app, &e).await,
    };
    let refuse = async |error, why: &str| visit.sso_refused(&app, client, error, why).await;
    // Each state is tried once: how long the comparison takes helps nobody.
    let Some(trip) = trip.filter(|t| t.state == get("state")) else {
        return refuse("sso_failed", "no such trip").await;
    };
    let code = get("code").to_owned();
    if code.is_empty() || !get("error").is_empty() {
        let why: String = get("error").chars().take(64).collect();
        let why = format!("the provider: {why:?}");
        return refuse("sso_failed", &why).await;
    }
    let person = match provider(&app).exchange(code, trip).await {
        Ok(Some(person)) => person,
        Ok(None) => return refuse("sso_no_email", "no verified email").await,
        Err(e) => return refuse("sso_failed", &format!("exchange: {e}")).await,
    };

    let fresh = app.keys.fresh();
    let (old, new) = (visit.session.clone(), fresh.hash.clone());
    let find = app.db.write(move |tx| {
        let old = old.as_deref();
        if !stands(tx, old, Timestamp::now())? {
            return Ok(Known::Ended);
        }
        match identities::user(tx, &person.issuer, &person.subject) {
            Err(Error::NotFound(What::Identity)) => {}
            id => {
                let id = id?;
                let user = users::get(tx, id)?;
                let stamp = password::stamp(&user.password_hash);
                let seconds = sessions::sign_in(tx, old, &new, id, &stamp, Timestamp::now())?;
                sessions::put(tx, &new, "flash", "auth.flash.logged_in")?;
                return Ok(Known::In(user.into(), seconds));
            }
        }
        match users::by_email(tx, &person.email) {
            Err(Error::NotFound(What::User)) => Ok(Known::Nobody(person)),
            user => {
                user?;
                let link = Pending::Link(Link {
                    email: person.email,
                    issuer: person.issuer,
                    subject: person.subject,
                });
                Ok(Known::Asked(keep(tx, old, &new, &link)?))
            }
        }
    });
    match find.await {
        Ok(Known::In(user, seconds)) => signed_in(&app, &visit, &fresh, &user, seconds, "/"),
        Ok(Known::Asked(seconds)) => {
            let mut res = see_other("/auth/oidc/link");
            fresh.set(&app, &mut res, seconds.unwrap_or_default());
            res
        }
        Ok(Known::Ended) => see_other("/login"),
        Ok(Known::Nobody(_)) if !provider(&app).config.auto_create => {
            refuse("sso_no_account", "no account").await
        }
        // As at the registration.
        Ok(Known::Nobody(person)) if !mail::is_address(&person.email) => {
            refuse("sso_no_email", "not an email address").await
        }
        Ok(Known::Nobody(person)) => create(&app, client, &visit, person).await,
        Err(e) => visit.failed(&app, &e).await,
    }
}

/// An account for somebody new, with a password that nobody knows.
async fn create(app: &App, client: Client, visit: &Visit, person: Identity) -> Response {
    let turn = match app.passwords.turn().await {
        Ok(turn) => turn,
        Err(e) => return visit.failed(app, &e).await,
    };
    let secret = URL_SAFE_NO_PAD.encode(random::<32>());
    let password = app.passwords.hash(turn, secret).await;
    // As long as the registration lets one be (DV-70).
    let name: String = person.name.chars().take(64).collect();
    let fresh = app.keys.fresh();
    let (old, new) = (visit.session.clone(), fresh.hash.clone());
    let done = app.db.write(move |tx| {
        let now = Timestamp::now();
        if !stands(tx, old.as_deref(), now)? {
            return Ok(None);
        }
        let id = users::create(tx, &person.email, &password, &name)?;
        identities::link(tx, id, &person.issuer, &person.subject)?;
        let stamp = password::stamp(&password);
        let seconds = sessions::sign_in(tx, old.as_deref(), &new, id, &stamp, now)?;
        Ok(Some((users::get(tx, id)?, seconds)))
    });
    match done.await {
        Ok(Some((user, seconds))) => signed_in(app, visit, &fresh, &user, seconds, "/onboarding"),
        Ok(None) => see_other("/login"),
        // Somebody registered the address, or this identity got in, a moment ago.
        Err(Error::Taken(_)) => {
            let why = "taken meanwhile";
            visit.sso_refused(app, client, "sso_failed", why).await
        }
        Err(e) => visit.failed(app, &e).await,
    }
}

/// `GET /auth/oidc/link`: asks for the password of the account.
pub(crate) async fn link_form(State(app): Shared, visit: Visit) -> Response {
    match visit.link(&app).await {
        Ok(Some(link)) => visit.link_page(&app, StatusCode::OK, "", &link).await,
        Ok(None) => see_other("/login"),
        Err(e) => visit.failed(&app, &e).await,
    }
}

/// `POST /auth/oidc/link`: with the password of the account the identity is linked and the person signed
/// in, after the code when there is a second step.
pub(crate) async fn link(
    State(app): Shared,
    Extension(client): Extension<Client>,
    visit: Visit,
    form: Posted,
) -> Response {
    const LATER: StatusCode = StatusCode::TOO_MANY_REQUESTS;
    const MANY: &str = "too_many_attempts";
    let fields = Fields::from(form);
    let [given, of] = ["password", "link"].map(|n| fields.get(n).to_owned());
    drop(fields); // as in `login`
    let link = match visit.link(&app).await {
        Ok(Some(link)) => link,
        Ok(None) => return see_other("/login"),
        Err(e) => return visit.failed(&app, &e).await,
    };
    if of != mark(&visit) {
        return see_other("/auth/oidc/link"); // to the form of the one that is open
    }
    let refuse = async |status, error, why| {
        event(Level::Warn, "link refused", client, why);
        visit.link_page(&app, status, error, &link).await
    };
    if !app.limits.login.allow(client.ip, Instant::now()) {
        return refuse(LATER, MANY, "too many from this address").await;
    }
    let (user, counter) = match visit.typed(&app, link.email.clone(), given).await {
        Ok(Typed::Right(user, counter)) => (user, counter),
        Ok(Typed::Nobody) => return see_other("/login"),
        Ok(Typed::Wrong) => {
            let status = StatusCode::UNAUTHORIZED;
            return refuse(status, "invalid_credentials", "wrong password").await;
        }
        Ok(Typed::Wait) => {
            return refuse(LATER, MANY, "too many wrong passwords for the account").await;
        }
        Err(e) => return visit.failed(&app, &e).await,
    };
    match visit.enter(&app, user, counter, Some(link.clone())).await {
        Ok(Some(res)) => res,
        Ok(None) => {
            if let Err(e) = visit.take_pending(&app).await {
                return visit.failed(&app, &e).await;
            }
            let status = StatusCode::CONFLICT;
            refuse(status, "sso_already_linked", "already linked").await
        }
        Err(e) => visit.failed(&app, &e).await,
    }
}
