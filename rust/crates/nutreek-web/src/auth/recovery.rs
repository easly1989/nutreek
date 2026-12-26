//! A new password for who lost theirs, through a link by mail (specs/auth.md, section 7). Nothing here
//! says whether an email has an account.

use std::fmt::Display;

use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::header::{CACHE_CONTROL, REFERRER_POLICY};
use axum::middleware::map_response;
use axum::routing::MethodRouter;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::SignedDuration;
use nutreek_store::{api_tokens, identities, passkeys, password_resets};
use sha2::{Digest, Sha256};
use tokio::time::{Instant as Clock, timeout_at};

use super::*;
use crate::mail::{LIMIT, Mailer};
use crate::session::random;

const LASTS: SignedDuration = SignedDuration::from_hours(1);
/// A link younger than this is not replaced.
const GAP: SignedDuration = SignedDuration::from_mins(15);
/// Where a session keeps the hash of the link that was opened in it (DV-71).
const LINK: &str = "reset";

#[derive(Template)]
#[template(path = "any_visitor.html")]
struct AnyVisitor<'a> {
    f: &'a Frame,
    title: String,
    content: String,
}

#[derive(Template)]
#[template(path = "any_visitor_signed_in.html")]
struct AnyVisitorSignedIn<'a> {
    f: &'a Frame,
    title: String,
    content: String,
}

#[derive(Template)]
#[template(path = "forgot.html")]
struct Forgot<'a> {
    f: &'a Frame,
    mail_is_down: bool,
    error: String,
    email: &'a str,
}

#[derive(Template)]
#[template(path = "forgot_sent.html")]
struct ForgotSent<'a> {
    f: &'a Frame,
    mail_is_down: bool,
}

#[derive(Template)]
#[template(path = "reset.html")]
struct Reset<'a> {
    f: &'a Frame,
    error: String,
    action: &'a str,
    /// Which link the form is for, see [`mark`]. Empty when the address says it.
    mark: &'a str,
}

#[derive(Template)]
#[template(path = "reset_expired.html")]
struct Expired<'a> {
    f: &'a Frame,
}

#[derive(Template)]
#[template(path = "mail_reset.html")]
struct Letter<'a> {
    lang: Lang,
    hello: &'a str,
    link: &'a str,
}

impl Letter<'_> {
    fn t(&self, key: &str) -> String {
        i18n::t(self.lang, &format!("mail.reset.{key}"))
    }
}

/// For the pages of a link: no cache keeps them, and no other site gets an address of theirs. With
/// `no-referrer` an older browser would not say where the form comes from, and it would be refused.
pub(crate) fn private(route: MethodRouter<Arc<App>>) -> MethodRouter<Arc<App>> {
    route.route_layer(map_response(async |mut res: Response| {
        let headers = res.headers_mut();
        headers.append(CACHE_CONTROL, HeaderValue::from_static("no-store"));
        headers.insert(REFERRER_POLICY, HeaderValue::from_static("same-origin"));
        res
    }))
}

/// What is kept of the token of a link.
pub(super) fn hash(token: &str) -> String {
    let hash = Sha256::digest(token);
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// Names a link in the form of `/reset`: another one opened in the same browser meanwhile must not get the
/// password that was meant for the first. It is worth nothing by itself: a hash of what is kept.
fn mark(link: &str) -> String {
    hash(link)
}

fn mailer(app: &App) -> &Mailer {
    app.settings.mail.as_ref().expect("Needs::Mail")
}

impl Visit {
    /// A page that somebody signed in can see too, in their layout. `key` is of its title.
    fn for_any(&self, status: StatusCode, f: &Frame, key: &str, page: &impl Template) -> Response {
        let content = match page.render() {
            Ok(html) => html,
            Err(e) => return self.plain_error(&e),
        };
        let title = f.t(key);
        if self.user.is_some() {
            self.page(status, &AnyVisitorSignedIn { f, title, content })
        } else {
            self.page(status, &AnyVisitor { f, title, content })
        }
    }

    async fn forgot(&self, app: &App, status: StatusCode, error: &str, email: &str) -> Response {
        let f = &self.frame(app).await;
        let page = Forgot {
            f,
            mail_is_down: mailer(app).is_down(),
            error: self.error(error),
            email,
        };
        self.for_any(status, f, "auth.forgot.title", &page)
    }

    async fn reset(
        &self,
        app: &App,
        status: StatusCode,
        error: &str,
        (action, mark): (&str, &str),
    ) -> Response {
        let f = &self.frame(app).await;
        let page = Reset {
            f,
            error: self.error(error),
            action,
            mark,
        };
        self.for_any(status, f, "auth.reset.title", &page)
    }

    async fn expired(&self, app: &App) -> Response {
        let f = &self.frame(app).await;
        self.for_any(
            StatusCode::GONE,
            f,
            "auth.reset.expired_title",
            &Expired { f },
        )
    }
}

pub(crate) async fn forgot_form(State(app): Shared, visit: Visit) -> Response {
    if visit.user.is_some() {
        return see_other("/");
    }
    visit.forgot(&app, StatusCode::OK, "", "").await
}

/// The answer is the same whether the account exists or not. The work comes after it, so its time says
/// nothing either.
pub(crate) async fn forgot(
    State(app): Shared,
    Extension(client): Extension<Client>,
    visit: Visit,
    form: Posted,
) -> Response {
    if !app.limits.forgot.allow(client.ip, Instant::now()) {
        drop(form);
        let status = StatusCode::TOO_MANY_REQUESTS;
        return visit.forgot(&app, status, "too_many_requests", "").await;
    }
    let email = Fields::from(form).get("email").trim().to_lowercase();
    // Go let in addresses with a name before them, "ada <ada@example.com>": they are still accounts.
    let bare = email
        .rsplit_once('<')
        .and_then(|(_, a)| a.strip_suffix('>'));
    if email.len() > mail::MAX_ADDRESS || !mail::is_address(bare.unwrap_or(&email)) {
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        return visit.forgot(&app, status, "email_invalid", &email).await;
    }
    // Neither limit shows in the answer.
    if app.limits.forgot_email.count(email.clone(), Instant::now()) {
        if let Ok(slot) = app.mails.clone().try_acquire_owned() {
            let lang = visit.lang;
            tokio::spawn(async move {
                mail_link(&app, email, lang).await;
                drop(slot);
            });
        } else {
            // Without who asked, nor for whom.
            let fields = [("reason", "too many mails at once".into())];
            log(Level::Warn, "password reset dropped", &fields);
        }
    }
    see_other("/forgot/sent")
}

/// Mails the link to the account behind `email`, if there is one and none went a moment ago. The mail
/// server is asked first, whoever the email is of: that it does not work must show for every email or
/// for none (DV-107). Then an outage costs nobody the link they can ask for either (DV-108).
pub(super) async fn mail_link(app: &App, email: String, lang: Lang) {
    let mailer = mailer(app);
    let failed = |what: &str, e: &dyn Display| {
        let fields = [("what", what.into()), ("err", e.to_string().into())];
        log(Level::Error, "password reset", &fields);
    };
    let by = Clock::now() + LIMIT;
    let work = async {
        let line = match mailer.open(by).await {
            Ok(line) => line,
            Err(e) => return failed("mail server", &e),
        };
        let (user, token) = match new_link(app, email).await {
            Ok(Some(new)) => new,
            Ok(None) => return line.close().await,
            Err(e) => return failed("new link", &e),
        };
        let lang = Lang::parse(&user.locale).unwrap_or(lang);
        let link = format!("{}/reset/{token}", app.settings.base_url);
        let hello = i18n::fill(lang, "mail.reset.hello", &[("Name", &user.display_name)]);
        let letter = Letter {
            lang,
            hello: &hello,
            link: &link,
        };
        let text = format!(
            "{hello}\n\n{}\n\n{link}\n\n{}\n",
            letter.t("intro"),
            letter.t("expiry")
        );
        let html = match letter.render() {
            Ok(html) => html,
            Err(e) => return failed("page", &e),
        };
        let mail = mailer.build(&user.email, &letter.t("subject"), &text, &html);
        let sent = match mail {
            Ok(mail) => line.send(&mail).await,
            Err(e) => Err(e),
        };
        if let Err(e) = sent {
            failed("send", &e);
        }
    };
    if timeout_at(by, work).await.is_err() {
        failed("mail server", &"it takes too long");
    }
}

/// The account and the token of a new link. `None`: nobody has the email, or a link went a moment ago.
async fn new_link(app: &App, email: String) -> Result<Option<(User, String)>, Error> {
    let token = URL_SAFE_NO_PAD.encode(random::<32>());
    let hash = hash(&token);
    let make = app.db.write(move |tx| {
        let user = match users::by_email(tx, &email) {
            Err(Error::NotFound(What::User)) => return Ok(None),
            user => user?,
        };
        let now = Timestamp::now();
        match password_resets::create(tx, id(&user)?, &hash, now, now + LASTS, GAP) {
            Err(Error::TooSoon) => Ok(None),
            made => made.map(|()| Some(user)),
        }
    });
    Ok(make.await?.map(|user| (user, token)))
}

/// `GET /forgot/sent`: the same page for everybody.
pub(crate) async fn forgot_sent(State(app): Shared, visit: Visit) -> Response {
    let f = &visit.frame(&app).await;
    let page = ForgotSent {
        f,
        mail_is_down: mailer(&app).is_down(),
    };
    visit.for_any(StatusCode::OK, f, "auth.forgot.sent_title", &page)
}

/// `GET /reset/{token}`, from the mail: a link that works goes into the session, and the browser to an
/// address without it (DV-71). It can be opened again as long as it works. The session always gets a new
/// token: somebody else may have put the old one into this browser, and would hold the link too.
pub(crate) async fn open(
    State(app): Shared,
    token: Result<Path<String>, PathRejection>,
    visit: Visit,
) -> Response {
    let hash = token.map(|Path(token)| hash(&token)).unwrap_or_default();
    let fresh = app.keys.fresh();
    let (old, new) = (visit.session.clone(), fresh.hash.clone());
    let user = visit.user.clone();
    let kept = app.db.write(move |tx| {
        let now = Timestamp::now();
        if !password_resets::is_valid(tx, &hash, now)? {
            return Ok(None);
        }
        let mut seconds = None;
        if let Some(old) = &old {
            if let Some(user) = user {
                let id = id(&user)?;
                if sessions::still_in(tx, old, id, &user.password_hash, now)? {
                    let stamp = password::stamp(&user.password_hash);
                    seconds = Some(sessions::sign_in(tx, Some(old), &new, id, &stamp, now)?);
                }
            }
            sessions::delete(tx, old)?; // of nobody: nothing in it goes on
        }
        if seconds.is_none() {
            seconds = sessions::open(tx, None, &new, now)?;
        }
        sessions::put(tx, &new, LINK, &hash)?;
        Ok(seconds)
    });
    match kept.await {
        Ok(Some(seconds)) => {
            let mut res = see_other("/reset");
            fresh.set(&app, &mut res, seconds);
            res
        }
        Ok(None) => visit.expired(&app).await,
        Err(e) => visit.failed(&app, &e).await,
    }
}

/// The hash of the link opened in the session.
async fn opened(app: &App, visit: &Visit) -> Result<String, Error> {
    let Some(session) = visit.session.clone() else {
        return Ok(String::new());
    };
    let link = app.db.read(move |c| sessions::peek(c, &session, LINK));
    Ok(link.await?.unwrap_or_default())
}

async fn works(app: &App, link: String) -> Result<bool, Error> {
    let valid = app
        .db
        .read(move |c| password_resets::is_valid(c, &link, Timestamp::now()));
    valid.await
}

/// `GET /reset`: the page to choose a new password.
pub(crate) async fn form(State(app): Shared, visit: Visit) -> Response {
    let valid = async {
        let link = opened(&app, &visit).await?;
        let mark = mark(&link);
        Ok(works(&app, link).await?.then_some(mark))
    };
    match valid.await {
        Ok(Some(mark)) => {
            let form = ("/reset", &*mark);
            visit.reset(&app, StatusCode::OK, "", form).await
        }
        Ok(None) => visit.expired(&app).await,
        Err(e) => visit.failed(&app, &e).await,
    }
}

/// `POST /reset`, from that page. A form for another link than the one of the session uses up neither.
pub(crate) async fn reset(State(app): Shared, visit: Visit, form: Posted) -> Response {
    let fields = Fields::from(form);
    let [given, of] = ["password", "link"].map(|n| fields.get(n).to_owned());
    drop(fields); // as in `login`
    let link = match opened(&app, &visit).await {
        Ok(link) => link,
        Err(e) => return visit.failed(&app, &e).await,
    };
    if link.is_empty() || of != mark(&link) {
        return visit.expired(&app).await;
    }
    choose(&app, &visit, link, ("/reset", &of), given).await
}

/// `POST /reset/{token}`: no page here sends it, only one that Go showed before the change of server.
pub(crate) async fn reset_by_address(
    State(app): Shared,
    token: Result<Path<String>, PathRejection>,
    visit: Visit,
    form: Posted,
) -> Response {
    let token = token.map(|Path(token)| token).unwrap_or_default();
    let action = format!("/reset/{}", crate::escape::url_query(&token));
    let given = Fields::from(form).get("password").to_owned();
    choose(&app, &visit, hash(&token), (&action, ""), given).await
}

/// Sets the password and uses the link up. One that is refused does not cost the link.
async fn choose(
    app: &Arc<App>,
    visit: &Visit,
    link: String,
    form: (&str, &str),
    given: String,
) -> Response {
    let error = match password::check(&given) {
        Err(BadLength::Short) => "password_short",
        Err(BadLength::Long) => "password_long",
        Ok(()) => "",
    };
    if !error.is_empty() {
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        return visit.reset(app, status, error, form).await;
    }
    // Before the work of the hash, which nobody without a link gets.
    match works(app, link.clone()).await {
        Ok(true) => {}
        Ok(false) => return visit.expired(app).await,
        Err(e) => return visit.failed(app, &e).await,
    }
    let turn = match app.passwords.turn().await {
        Ok(turn) => turn,
        Err(e) => return visit.failed(app, &e).await,
    };
    let new = app.passwords.hash(turn, given).await;
    let stamp = password::stamp(&new);
    let fresh = app.keys.fresh();
    let (old, session) = (visit.session.clone(), fresh.hash.clone());
    // One transaction: the new password and everything that must end with the old one (DV-109).
    let done = app.db.write(move |tx| {
        let now = Timestamp::now();
        let id = match password_resets::consume(tx, &link, now) {
            Err(Error::NotFound(What::Reset)) => return Ok(None),
            id => id?,
        };
        users::set_password(tx, id, &new)?;
        api_tokens::revoke_all(tx, id)?;
        identities::unlink_all(tx, id)?;
        two_factor::clear(tx, id)?;
        passkeys::delete_all(tx, id)?;
        // This browser may be signed in to another account: it is out of that one too.
        if let Some(old) = old {
            sessions::delete(tx, &old)?;
        }
        let seconds = sessions::open(tx, None, &session, now)?;
        sessions::delete_others(tx, id, &session)?;
        sessions::put(tx, &session, "flash", "auth.flash.password_reset")?;
        Ok(Some((users::get(tx, id)?, seconds)))
    });
    match done.await {
        Ok(Some((user, seconds))) => {
            security::done("password reset", &user);
            let mut res = see_other("/login");
            if let Some(seconds) = seconds {
                fresh.set(app, &mut res, seconds);
            }
            visit.devices.remember(app, &mut res, &user.email, &stamp);
            res
        }
        Ok(None) => visit.expired(app).await,
        Err(e) => visit.failed(app, &e).await,
    }
}
