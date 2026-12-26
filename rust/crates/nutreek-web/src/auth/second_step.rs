//! The second step of a sign-in (specs/auth.md, section 8): after the password, a code of the
//! authenticator app, one by email or a recovery code.

use axum::extract::Query;
use jiff::SignedDuration;
use nutreek_domain::mfa;
use nutreek_store::two_factor::State as Methods;

use super::*;
use crate::session::random;

/// How long the request waits for the mail with a code.
const SEND: Duration = Duration::from_secs(30);
const CODE_LASTS: SignedDuration = SignedDuration::from_mins(10);
/// Where a session keeps the identity to link once the code is right: it ends with the step.
pub(super) const LINK: &str = "second_step.link";

#[derive(Template)]
#[template(path = "second_step.html")]
struct Page {
    f: Frame,
    error: String,
    /// The code the form asks for.
    way: Way,
    /// The other ways there are, beside a recovery code.
    has_app: bool,
    has_email: bool,
    /// Where the code goes.
    email: String,
    sent: Sent,
}

/// What the page says of the last mail.
#[derive(Clone, Copy, PartialEq)]
enum Sent {
    Nothing,
    Again,
    Failed,
}

/// Which code is asked for.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Way {
    App,
    Email,
    Recovery,
}

impl Way {
    /// The one that was asked for if the account has it, else that of the app, else the email. Without
    /// both, as when the key or the mail server of the operator is gone, only a recovery code is left
    /// (DV-86, DV-111).
    pub fn of(app: &App, methods: &Methods, asked: &str) -> Self {
        let has_email = methods.email_on && app.settings.mail.is_some();
        match asked {
            "recovery" => Self::Recovery,
            "email" if has_email => Self::Email,
            _ if secret(app, methods, true).is_some() => Self::App,
            _ if has_email => Self::Email,
            _ => Self::Recovery,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::App => "totp",
            Self::Email => "email",
            Self::Recovery => "recovery",
        }
    }
}

/// A code that is stored and has to be mailed.
pub(super) struct Code {
    user: UserId,
    salt: String,
    code: String,
}

impl Code {
    /// `None`: one went a moment ago, and that one goes on.
    pub fn new(
        tx: &Write<'_>,
        user: UserId,
        methods: &Methods,
        now: Timestamp,
    ) -> Result<Option<Self>, Error> {
        if methods.has_new_email_code(now) {
            return Ok(None);
        }
        let salt = security::salt();
        let code = mfa::email_code(|| u32::from_ne_bytes(random()));
        two_factor::store_email_code(tx, user, &salt, &code, now + CODE_LASTS, now)?;
        Ok(Some(Self { user, salt, code }))
    }
}

/// A code as it was typed.
pub(super) fn digits(typed: &str) -> String {
    typed.trim().replace(' ', "")
}

#[derive(Template)]
#[template(path = "mail_code.html")]
struct Letter<'a> {
    lang: Lang,
    hello: &'a str,
    code: &'a str,
}

impl Letter<'_> {
    fn t(&self, key: &str) -> String {
        i18n::t(self.lang, &format!("mail.code.{key}"))
    }
}

/// Whether the person has a code coming. The request waits for the mail server, so that the page can say
/// when it failed (DV-110); then another code may go at once. A task of its own: who leaves meanwhile
/// must not stop it half way, with a code that seems to have gone.
pub(super) async fn mail_code(app: &Arc<App>, user: &User, code: Option<Code>) -> bool {
    let Some(new) = code else {
        return true;
    };
    let (app, user) = (app.clone(), user.clone());
    let sent = tokio::spawn(async move { send(&app, &user, new).await });
    sent.await.unwrap_or(false)
}

async fn send(app: &App, user: &User, new: Code) -> bool {
    let lang = Lang::parse(&user.locale).unwrap_or(Lang::En);
    let hello = i18n::fill(lang, "mail.reset.hello", &[("Name", &user.display_name)]);
    let letter = Letter {
        lang,
        hello: &hello,
        code: &new.code,
    };
    let (intro, expiry) = (letter.t("intro"), letter.t("expiry"));
    let text = format!("{hello}\n\n{intro} {}\n\n{expiry}\n", new.code);
    let subject = letter.t("subject");
    let sent = match (&app.settings.mail, letter.render()) {
        (Some(mailer), Ok(html)) => {
            let sent = mailer.send(SEND, &user.email, &subject, &text, &html);
            sent.await.map_err(|e| e.to_string())
        }
        (None, _) => Err("no mail server".to_owned()),
        (_, Err(e)) => Err(e.to_string()),
    };
    let Err(e) = sent else {
        return true;
    };
    let fields = [("user_id", user.id.into()), ("err", e.into())];
    log(Level::Error, "code not mailed", &fields);
    let undo = app
        .db
        .write(move |tx| two_factor::email_code_failed(tx, new.user, &new.salt));
    if let Err(e) = undo.await {
        let fields = [("err", e.to_string().into())];
        log(Level::Warn, "the next code has to wait", &fields);
    }
    false
}

/// "a***@example.com".
fn mask(email: &str) -> String {
    match (email.chars().next(), email.rfind('@')) {
        (Some(first), Some(at)) if at > 0 => format!("{first}***{}", &email[at..]),
        _ => email.to_owned(),
    }
}

/// How a try ended.
enum Done {
    /// Nobody waits for a code in this session.
    Nobody,
    Refused(StatusCode, &'static str, Methods, Box<User>),
    In(Box<User>, i64),
    /// The code was right, but the identity to link, or the account, got another link meanwhile.
    Linked,
}

/// The secret of the app that is on, or with `on` false of one that is not confirmed yet. `None` too
/// when the key does not open it (DV-86, DV-88).
pub(super) fn secret(app: &App, methods: &Methods, on: bool) -> Option<String> {
    let key = app.settings.secret.as_ref();
    let key = key.filter(|_| methods.totp_on == on)?;
    key.open(&methods.totp_secret).ok()
}

impl Visit {
    async fn second_step(
        &self,
        app: &App,
        status: StatusCode,
        asked: &str,
        error: String,
        sent: Sent,
        (user, methods): (&User, &Methods),
    ) -> Response {
        let page = Page {
            f: self.frame(app).await,
            error,
            way: Way::of(app, methods, asked),
            has_app: secret(app, methods, true).is_some(),
            has_email: methods.email_on && app.settings.mail.is_some(),
            email: mask(&user.email),
            sent,
        };
        self.page(status, &page)
    }
}

pub(crate) async fn form(
    State(app): Shared,
    Query(query): Query<Vec<(String, String)>>,
    visit: Visit,
) -> Response {
    let Some(session) = visit.session.clone() else {
        return see_other("/login");
    };
    let find = app
        .db
        .read(move |c| two_factor::waiting(c, &session, Timestamp::now()));
    let (user, methods) = match find.await {
        Ok(Some(found)) => found,
        Ok(None) => return see_other("/login"),
        Err(e) => return visit.failed(&app, &e).await,
    };
    let get = |name| query.iter().find(|(n, _)| n == name);
    let get = |name| get(name).map_or("", |(_, value)| value);
    let sent = match get("sent") {
        "1" => Sent::Again,
        "0" => Sent::Failed,
        _ => Sent::Nothing,
    };
    let (status, of) = (StatusCode::OK, (&user, &methods));
    visit
        .second_step(&app, status, get("m"), String::new(), sent, of)
        .await
}

/// `POST /login/2fa/email`: a code by email, or another one.
pub(crate) async fn send_again(
    State(app): Shared,
    Extension(client): Extension<Client>,
    visit: Visit,
) -> Response {
    let Some(session) = visit.session.clone() else {
        return see_other("/login");
    };
    let site = app.clone();
    let make = app.db.write(move |tx| {
        let now = Timestamp::now();
        let Some((user, methods)) = two_factor::waiting(tx, &session, now)? else {
            return Ok(None);
        };
        if Way::of(&site, &methods, "email") != Way::Email
            || !site.limits.second_step.allow(client.ip, Instant::now())
        {
            return Ok(Some(None));
        }
        let code = Code::new(tx, id(&user)?, &methods, now)?;
        Ok(Some(Some((user, code))))
    });
    match make.await {
        Ok(Some(Some((user, code)))) => match mail_code(&app, &user, code).await {
            true => see_other("/login/2fa?m=email&sent=1"),
            false => see_other("/login/2fa?m=email&sent=0"),
        },
        Ok(Some(None)) => see_other("/login/2fa"),
        Ok(None) => see_other("/login"),
        Err(e) => visit.failed(&app, &e).await,
    }
}

pub(crate) async fn check(
    State(app): Shared,
    Extension(client): Extension<Client>,
    visit: Visit,
    form: Posted,
) -> Response {
    let fields = Fields::from(form);
    let asked = fields.get("method").to_owned();
    let code = fields.get("code").to_owned();
    drop(fields); // as in `login`
    let Some(old) = visit.session.clone() else {
        return see_other("/login");
    };
    let fresh = app.keys.fresh();
    let new = fresh.hash.clone();
    let (site, method) = (app.clone(), asked.clone());
    // One transaction, so two requests with the same code come one after the other. A wrong code is no
    // error of it: the try has to stay counted.
    let done = app.db.write(move |tx| {
        let now = Timestamp::now();
        let Some((user, methods)) = two_factor::waiting(tx, &old, now)? else {
            return Ok(Done::Nobody);
        };
        let id = id(&user)?;
        if !site.limits.second_step.allow(client.ip, Instant::now())
            || !two_factor::reserve(tx, id, now)?
        {
            let status = StatusCode::TOO_MANY_REQUESTS;
            return Ok(Done::Refused(
                status,
                "too many codes",
                methods,
                user.into(),
            ));
        }
        let right = match Way::of(&site, &methods, &method) {
            Way::App => {
                let key = secret(&site, &methods, true).unwrap_or_default();
                match mfa::verify(&key, &code, now.as_second(), methods.last_step) {
                    Some(step) => two_factor::use_step(tx, id, step)?,
                    None => false,
                }
            }
            Way::Email => two_factor::use_email_code(tx, id, &digits(&code), now)?,
            Way::Recovery => {
                let code = mfa::normalize_recovery(&code);
                two_factor::use_recovery_code(tx, id, &code, now)?
            }
        };
        if !right {
            let methods = two_factor::get(tx, id)?;
            return Ok(Done::Refused(
                StatusCode::UNAUTHORIZED,
                "wrong code",
                methods,
                user.into(),
            ));
        }
        two_factor::reset_failures(tx, id)?;
        if let Some(text) = sessions::peek(tx, &old, LINK)? {
            let link = serde_json::from_str::<sso::Link>(&text);
            let link = link.map_err(|_| Error::Invalid("identity to link"))?;
            if !link.is_free(tx, id)? {
                sessions::delete(tx, &old)?;
                return Ok(Done::Linked);
            }
            link.make(tx, id)?;
        }
        let stamp = password::stamp(&user.password_hash);
        let seconds = sessions::sign_in(tx, Some(&old), &new, id, &stamp, now)?;
        sessions::put(tx, &new, "flash", "auth.flash.logged_in")?;
        Ok(Done::In(user.into(), seconds))
    });
    match done.await {
        Ok(Done::In(user, seconds)) => signed_in(&app, &visit, &fresh, &user, seconds, "/"),
        Ok(Done::Linked) => {
            event(Level::Warn, "link refused", client, "already linked");
            let status = StatusCode::CONFLICT;
            visit.login(&app, status, "sso_already_linked", "").await
        }
        Ok(Done::Refused(status, why, methods, user)) => {
            event(Level::Warn, "sign-in refused", client, why);
            let locked = status == StatusCode::TOO_MANY_REQUESTS;
            let error = if locked || methods.is_locked(Timestamp::now()) {
                i18n::t(visit.lang, "security.mfa.err_locked")
            } else {
                let left = methods.tries_left().to_string();
                i18n::fill(visit.lang, "security.mfa.err_code", &[("Left", &left)])
            };
            let of = (&*user, &methods);
            visit
                .second_step(&app, status, &asked, error, Sent::Nothing, of)
                .await
        }
        Ok(Done::Nobody) => see_other("/login"),
        Err(e) => visit.failed(&app, &e).await,
    }
}
