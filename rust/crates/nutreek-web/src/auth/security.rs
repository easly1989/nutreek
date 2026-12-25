//! The settings of the second step (specs/auth.md, section 8): the authenticator app and the recovery
//! codes. The page also lists the passkeys (`passkeys.rs`). The code by email comes with the mailer: there
//! is no form for it yet (DV-91).

use axum::http::header::CACHE_CONTROL;
use jiff::tz::TimeZone;
use nutreek_domain::{date, mfa};
use nutreek_store::passkeys::{self, Passkey};
use nutreek_store::two_factor::State as Methods;

use super::account::{self, Me, Refused};
use super::second_step::secret;
use super::*;
use crate::session::random;

/// Where a session keeps the sealed secret that it was shown, to show it again (DV-89).
const SHOWN: &str = "totp";

#[derive(Template)]
#[template(path = "settings_security.html")]
struct Security {
    f: Frame,
    has_key: bool,
    has_mail: bool,
    methods: Methods,
    /// `None` when this app has no passkeys.
    passkeys: Option<Vec<Passkey>>,
    codes_left: i64,
}

impl Security {
    /// When a passkey was last used, on the clock of the server as in Go.
    fn used(&self, passkey: &Passkey) -> String {
        let Some(at) = passkey.last_used_at else {
            return self.f.t("security.passkey.unused");
        };
        let day = TimeZone::system().to_datetime(at).date();
        let month = date::month(self.f.lang, day);
        let args = [("Day", &*day.day().to_string()), ("Month", &month)];
        i18n::fill(self.f.lang, "security.passkey.used", &args)
    }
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
    /// Whether the password asked again is right. As in Go, one try too many is a no like another, and
    /// so is a stored text that is no hash.
    pub(super) async fn try_password(
        &self,
        app: &App,
        user: &User,
        given: String,
    ) -> Result<bool, Error> {
        match account::confirm(app, self, user, given).await {
            Ok(()) => Ok(true),
            Err(Refused::TooMany | Refused::Wrong | Refused::Failed(Error::Invalid(_))) => {
                Ok(false)
            }
            Err(Refused::Failed(e)) => Err(e),
        }
    }

    pub(super) async fn password_ok(
        &self,
        app: &App,
        user: &User,
        given: String,
    ) -> Result<bool, Response> {
        match self.try_password(app, user, given).await {
            Ok(right) => Ok(right),
            Err(e) => Err(self.failed(app, &e).await),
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

pub(super) fn back() -> Response {
    see_other("/settings/sicurezza")
}

pub(super) fn done(what: &str, user: &User) {
    log(Level::Info, what, &[("user_id", user.id.into())]);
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
pub(super) async fn page(app: &App, user: &User, visit: &Visit) -> Answer {
    let on = app.settings.passkeys.is_some();
    let read = visit.look(app, user, move |c, id| {
        let methods = two_factor::get(c, id)?;
        let passkeys = on.then(|| passkeys::list(c, id)).transpose()?;
        Ok((methods, passkeys, two_factor::recovery_codes_left(c, id)?))
    });
    let (methods, passkeys, codes_left) = read.await?;
    let page = Security {
        f: visit.frame(app).await,
        has_key: app.settings.secret.is_some(),
        has_mail: app.settings.mail,
        methods,
        passkeys,
        codes_left,
    };
    Ok(visit.page(StatusCode::OK, &page))
}

/// Step 1: the QR code. A secret that is not confirmed yet is kept for the session that made it, so the
/// page can be loaded again; any other makes a new one (DV-89).
pub(crate) async fn scan(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
) -> Answer {
    let Some(sealer) = app.settings.secret.clone() else {
        return Ok(back());
    };
    let site = app.clone();
    let secret = visit.act(&app, &user, move |tx, session, id| {
        let methods = two_factor::get(tx, id)?;
        if methods.totp_on {
            return Ok(None);
        }
        let shown = sessions::take(tx, session, SHOWN)?;
        if shown.is_some_and(|shown| shown == methods.totp_secret)
            && let Some(secret) = secret(&site, &methods, false)
        {
            sessions::put(tx, session, SHOWN, &methods.totp_secret)?;
            return Ok(Some(secret));
        }
        let secret = mfa::secret(random());
        let sealed = sealer.seal(&secret, random());
        let sealed = sealed.map_err(|_| Error::Invalid("secret of an app"))?;
        two_factor::set_pending_totp(tx, id, &sealed)?;
        sessions::put(tx, session, SHOWN, &sealed)?;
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
    let methods = visit.look(&app, &user, two_factor::get);
    if secret(&app, &methods.await?, false).is_none() {
        return Ok(back());
    }
    Ok(visit.confirm_page(&app, StatusCode::OK, "").await)
}

/// A right code turns the app on, with the password. This session gets another token and the others
/// end (DV-90).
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
    let methods = visit.look(&app, &user, two_factor::get);
    let methods = methods.await?;
    let Some(secret) = secret(&app, &methods, false) else {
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
    let fresh = app.keys.fresh();
    let session = fresh.hash.clone();
    let stamp = password::stamp(&user.password_hash);
    let on = visit.act(&app, &user, move |tx, old, id| {
        let now = two_factor::get(tx, id)?;
        if now.totp_on || now.totp_secret != methods.totp_secret {
            return Ok(None); // another page was faster
        }
        two_factor::enable_totp(tx, id, step)?;
        let seconds = sessions::sign_in(tx, Some(old), &session, id, &stamp, Timestamp::now())?;
        sessions::delete_others(tx, id, &session)?;
        sessions::take(tx, &session, SHOWN)?;
        // Those of a method that was on before stay.
        let first = two_factor::recovery_codes_left(tx, id)? == 0;
        if first {
            two_factor::replace_recovery_codes(tx, id, &new)?;
        } else {
            sessions::put(tx, &session, "flash", "security.flash.on")?;
        }
        Ok(Some((first, seconds)))
    });
    let Some((first, seconds)) = on.await? else {
        return Ok(back());
    };
    done("authenticator app on", &user);
    let mut res = if first {
        visit.show_codes(&app, codes).await
    } else {
        back()
    };
    fresh.set(&app, &mut res, seconds);
    Ok(res)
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
    let methods = visit.look(&app, &user, two_factor::get);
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
