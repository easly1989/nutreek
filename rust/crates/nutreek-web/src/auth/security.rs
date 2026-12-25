//! The settings of the second step (specs/auth.md, section 8): the authenticator app and the recovery
//! codes. The code by email and the passkeys come with later slices: the page shows them as an
//! instance that has no mail server and no public address does.

use axum::http::header::CACHE_CONTROL;
use nutreek_domain::id::UserId;
use nutreek_domain::mfa;
use nutreek_store::Write;
use nutreek_store::two_factor::State as Methods;

use super::account::{self, Me, Refused, id};
use super::*;
use crate::session::random;

/// `Err` is an answer too: the sign-in for a session that ended, or the page of a failure.
type Answer = Result<Response, Response>;

#[derive(Template)]
#[template(path = "settings_security.html")]
struct Security {
    f: Frame,
    has_key: bool,
    methods: Methods,
    codes_left: i64,
}

#[derive(Template)]
#[template(path = "security_scan.html")]
struct Scan {
    f: Frame,
    svg: String,
    key: String,
}

#[derive(Template)]
#[template(path = "security_confirm.html")]
struct Confirm {
    f: Frame,
    error: String,
}

#[derive(Template)]
#[template(path = "security_codes.html")]
struct Codes {
    f: Frame,
    codes: Vec<(String, String)>,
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
        let Some(session) = self.session.clone() else {
            return Err(see_other("/login"));
        };
        let done = async {
            let (id, hash) = (id(user)?, user.password_hash.clone());
            let act = app.db.write(move |tx| {
                let still = sessions::still_in(tx, &session, id, &hash, Timestamp::now())?;
                still.then(|| f(tx, &session, id)).transpose()
            });
            act.await
        };
        match done.await {
            Ok(Some(out)) => Ok(out),
            Ok(None) => Err(see_other("/login")),
            Err(e) => Err(self.failed(app, &e).await),
        }
    }

    /// Whether the password asked again is right. As in Go, one try too many is a no like another, and
    /// so is a stored text that is no hash.
    async fn password_ok(&self, app: &App, user: &User, given: String) -> Result<bool, Response> {
        match account::confirm(app, self, user, given).await {
            Ok(()) => Ok(true),
            Err(Refused::TooMany | Refused::Wrong | Refused::Failed(Error::Invalid(_))) => {
                Ok(false)
            }
            Err(Refused::Failed(e)) => Err(self.failed(app, &e).await),
        }
    }

    /// A page with a secret: the browser must not keep it.
    fn secret_page(&self, page: &impl Template) -> Response {
        let mut res = self.page(StatusCode::OK, page);
        let secret = HeaderValue::from_static("no-store");
        res.headers_mut().insert(CACHE_CONTROL, secret);
        res
    }

    async fn show_codes(&self, app: &App, codes: Vec<(String, String)>) -> Response {
        let f = self.frame(app).await;
        self.secret_page(&Codes { f, codes })
    }

    async fn confirm_page(&self, app: &App, status: StatusCode, error: &str) -> Response {
        let f = self.frame(app).await;
        let error = error.to_owned();
        self.page(status, &Confirm { f, error })
    }
}

fn back() -> Response {
    see_other("/settings/sicurezza")
}

fn done(what: &str, user: &User) {
    log(Level::Info, what, &[("user_id", user.id.into())]);
}

/// The secret of an app that is not confirmed yet, when the key opens it.
fn unconfirmed(app: &App, methods: &Methods) -> Option<String> {
    let key = app.settings.secret.as_ref().filter(|_| !methods.totp_on)?;
    key.open(&methods.totp_secret).ok()
}

/// Pairs of a salt and a code.
fn draw_codes() -> Vec<(String, String)> {
    let salt = || {
        let bytes: [u8; 12] = random();
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    };
    let code = || mfa::recovery_code(|| random::<1>()[0]);
    (0..mfa::RECOVERY_CODES).map(|_| (salt(), code())).collect()
}

/// `GET /settings/sicurezza`.
pub(super) async fn page(app: &App, user: &User, visit: &Visit) -> Response {
    let read = visit.act(app, user, |tx, _, id| {
        let methods = two_factor::get(tx, id)?;
        Ok((methods, two_factor::recovery_codes_left(tx, id)?))
    });
    let (methods, codes_left) = match read.await {
        Ok(found) => found,
        Err(res) => return res,
    };
    let page = Security {
        f: visit.frame(app).await,
        has_key: app.settings.secret.is_some(),
        methods,
        codes_left,
    };
    visit.page(StatusCode::OK, &page)
}

/// Step 1: the QR code. A secret that is not confirmed yet is kept, so the page can be loaded again.
pub(crate) async fn scan(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let Some(sealer) = app.settings.secret.clone() else {
        return Ok(back());
    };
    let site = app.clone();
    let secret = visit.act(&app, &user, move |tx, _, id| {
        let methods = two_factor::get(tx, id)?;
        if methods.totp_on {
            return Ok(None);
        }
        if let Some(secret) = unconfirmed(&site, &methods) {
            return Ok(Some(secret));
        }
        let secret = mfa::secret(random());
        let sealed = sealer.seal(&secret, random());
        let sealed = sealed.map_err(|_| Error::Invalid("secret of an app"))?;
        two_factor::set_pending_totp(tx, id, &sealed)?;
        Ok(Some(secret))
    });
    let Some(secret) = secret.await? else {
        return Ok(back());
    };
    // Only an email that Go stored can be too long.
    let Some(svg) = mfa::qr_svg(&mfa::uri(&user.email, &secret)) else {
        return Err(visit.failed(&app, &Error::Invalid("email")).await);
    };
    Ok(visit.secret_page(&Scan {
        f: visit.frame(&app).await,
        svg,
        key: mfa::format_key(&secret),
    }))
}

/// Step 2: the code the app shows.
pub(crate) async fn confirm_form(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let methods = visit.act(&app, &user, |tx, _, id| two_factor::get(tx, id));
    if unconfirmed(&app, &methods.await?).is_none() {
        return Ok(back());
    }
    Ok(visit.confirm_page(&app, StatusCode::OK, "").await)
}

/// A right code turns the app on, with the password: a stolen session alone must not.
pub(crate) async fn confirm(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    Extension(client): Extension<Client>,
    visit: Visit,
    form: Posted,
) -> Answer {
    let fields = Fields::from(form);
    let [code, given] = ["code", "password"].map(|n| fields.get(n).to_owned());
    drop(fields); // as in `login`
    let methods = visit.act(&app, &user, |tx, _, id| two_factor::get(tx, id));
    let methods = methods.await?;
    let Some(secret) = unconfirmed(&app, &methods) else {
        return Ok(back());
    };
    let step = mfa::verify(&secret, &code, Timestamp::now().as_second(), 0);
    let right = step.is_some()
        && visit.password_ok(&app, &user, given).await?
        && app.limits.second_step.allow(client.ip, Instant::now());
    let Some(step) = step.filter(|_| right) else {
        let error = i18n::t(visit.lang, "security.totp.err_code");
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        return Ok(visit.confirm_page(&app, status, &error).await);
    };
    let codes = draw_codes();
    let new = codes.clone();
    let on = visit.act(&app, &user, move |tx, session, id| {
        let now = two_factor::get(tx, id)?;
        if now.totp_on || now.totp_secret != methods.totp_secret {
            return Ok(None); // another page was faster
        }
        two_factor::enable_totp(tx, id, step)?;
        // Those of a method that was on before stay.
        let first = two_factor::recovery_codes_left(tx, id)? == 0;
        if first {
            two_factor::replace_recovery_codes(tx, id, &new)?;
        } else {
            sessions::put(tx, session, "flash", "security.flash.on")?;
        }
        Ok(Some(first))
    });
    let Some(first) = on.await? else {
        return Ok(back());
    };
    done("authenticator app on", &user);
    Ok(if first {
        visit.show_codes(&app, codes).await
    } else {
        back()
    })
}

pub(crate) async fn disable(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    form: Posted,
) -> Answer {
    let given = Fields::from(form).get("password").to_owned();
    let right = visit.password_ok(&app, &user, given).await?;
    let off = visit.act(&app, &user, move |tx, session, id| {
        if !right {
            return sessions::put(tx, session, "flash", "security.flash.err_password");
        }
        two_factor::disable_totp(tx, id)?;
        if !two_factor::get(tx, id)?.is_on() {
            two_factor::replace_recovery_codes(tx, id, &[])?;
        }
        sessions::put(tx, session, "flash", "security.flash.off")
    });
    off.await?;
    if right {
        done("authenticator app off", &user);
    }
    Ok(back())
}

/// New recovery codes: the old ones are worth nothing.
pub(crate) async fn new_codes(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    form: Posted,
) -> Answer {
    let given = Fields::from(form).get("password").to_owned();
    let methods = visit.act(&app, &user, |tx, _, id| two_factor::get(tx, id));
    if !methods.await?.is_on() {
        return Ok(back());
    }
    let right = visit.password_ok(&app, &user, given).await?;
    let codes = draw_codes();
    let new = codes.clone();
    let made = visit.act(&app, &user, move |tx, session, id| {
        if !right {
            sessions::put(tx, session, "flash", "security.flash.err_password")?;
            return Ok(false);
        }
        let on = two_factor::get(tx, id)?.is_on();
        if on {
            two_factor::replace_recovery_codes(tx, id, &new)?;
        }
        Ok(on)
    });
    if !made.await? {
        return Ok(back());
    }
    done("new recovery codes", &user);
    Ok(visit.show_codes(&app, codes).await)
}
