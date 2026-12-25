//! The second step of a sign-in (specs/auth.md, section 8): after the password, a code of the
//! authenticator app or a recovery code. The code by email comes with the mailer: until then who has
//! only that uses a recovery code (DV-92).

use axum::extract::Query;
use nutreek_domain::mfa;
use nutreek_store::two_factor::State as Methods;

use super::*;

#[derive(Template)]
#[template(path = "second_step.html")]
struct Page {
    f: Frame,
    error: String,
    /// The form asks for a recovery code, not for one of the app.
    recovery: bool,
    /// There is an app to go back to.
    app: bool,
}

/// How a try ended.
enum Done {
    /// Nobody waits for a code in this session.
    Nobody,
    Refused(StatusCode, &'static str, Methods),
    In(Box<User>, i64),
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
        methods: &Methods,
    ) -> Response {
        let has_app = secret(app, methods, true).is_some();
        let page = Page {
            f: self.frame(app).await,
            error,
            recovery: !has_app || asked == "recovery",
            app: has_app,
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
    let methods = match find.await {
        Ok(Some((_, methods))) => methods,
        Ok(None) => return see_other("/login"),
        Err(e) => return visit.failed(&app, &e).await,
    };
    let asked = query.iter().find(|(name, _)| name == "m");
    let asked = asked.map_or("", |(_, method)| method);
    visit
        .second_step(&app, StatusCode::OK, asked, String::new(), &methods)
        .await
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
    let (site, recovery) = (app.clone(), asked == "recovery");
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
            return Ok(Done::Refused(status, "too many codes", methods));
        }
        let right = match secret(&site, &methods, true).filter(|_| !recovery) {
            Some(key) => match mfa::verify(&key, &code, now.as_second(), methods.last_step) {
                Some(step) => two_factor::use_step(tx, id, step)?,
                None => false,
            },
            None => two_factor::use_recovery_code(tx, id, &mfa::normalize_recovery(&code), now)?,
        };
        if !right {
            let methods = two_factor::get(tx, id)?;
            return Ok(Done::Refused(
                StatusCode::UNAUTHORIZED,
                "wrong code",
                methods,
            ));
        }
        two_factor::reset_failures(tx, id)?;
        let stamp = password::stamp(&user.password_hash);
        let seconds = sessions::sign_in(tx, Some(&old), &new, id, &stamp, now)?;
        sessions::put(tx, &new, "flash", "auth.flash.logged_in")?;
        Ok(Done::In(user.into(), seconds))
    });
    match done.await {
        Ok(Done::In(user, seconds)) => {
            log(Level::Info, "signed in", &[("user_id", user.id.into())]);
            let mut res = see_other("/");
            fresh.set(&app, &mut res, seconds);
            let stamp = password::stamp(&user.password_hash);
            visit.devices.remember(&app, &mut res, &user.email, &stamp);
            res
        }
        Ok(Done::Refused(status, why, methods)) => {
            event(Level::Warn, "sign-in refused", client, why);
            let locked = status == StatusCode::TOO_MANY_REQUESTS;
            let error = if locked || methods.is_locked(Timestamp::now()) {
                i18n::t(visit.lang, "security.mfa.err_locked")
            } else {
                let left = methods.tries_left().to_string();
                i18n::fill(visit.lang, "security.mfa.err_code", &[("Left", &left)])
            };
            visit
                .second_step(&app, status, &asked, error, &methods)
                .await
        }
        Ok(Done::Nobody) => see_other("/login"),
        Err(e) => visit.failed(&app, &e).await,
    }
}
