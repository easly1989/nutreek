//! Passkeys (specs/auth.md, section 9): the sign-in with one, and adding and removing them. `passkey.js`
//! of the Go app carries the JSON between here and the browser. What is stored is the JSON of go-webauthn:
//! a passkey made in one app signs in to the other.

use axum::body::Bytes;
use axum::extract::rejection::{BytesRejection, PathRejection};
use axum::extract::{DefaultBodyLimit, Path};
use axum::http::header::CACHE_CONTROL;
use axum::middleware::map_response;
use axum::routing::MethodRouter;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use nutreek_store::passkeys::{self as store, Passkey};
use passkey_auth::{
    Attachment, AuthenticationResponse, AuthenticationState, CosePublicKey, CredentialId,
    PasskeyCredential, RegistrationResponse, RegistrationState, Webauthn,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::{Host, Url};

use super::account::Me;
use super::security::{back, done};
use super::*;
use crate::api;
use crate::layers::not_found;
use crate::session::random;

const MAX_BODY: usize = 64 << 10;
/// How long a ceremony may take. The library has the same limit.
const SECONDS: u64 = 300;
/// Where a session keeps each ceremony until its second half.
const SIGN_IN: &str = "passkey_sign_in";
const ADD: &str = "passkey_add";
/// Those of go-webauthn, the preferred one first.
const ALGORITHMS: [i64; 10] = [-7, -35, -36, -257, -258, -259, -37, -38, -39, -8];

/// This app as the browsers and the authenticators know it.
#[derive(Clone)]
pub struct Passkeys(Webauthn);

impl Passkeys {
    /// `base_url` is the public address: its path does not count. A browser takes no passkey for an IP
    /// address, and Go does not start with one either.
    pub fn new(base_url: &str) -> Result<Self, &'static str> {
        let url = Url::parse(base_url).map_err(|_| "NUTREEK_BASE_URL: not an address")?;
        let Some(Host::Domain(name)) = url.host() else {
            return Err("NUTREEK_BASE_URL: passkeys need a name, not an IP address");
        };
        let origin = url.origin().ascii_serialization();
        let app = Webauthn::new(name, "Nutreek", &origin)
            .require_user_verification(true)
            .require_user_handle(true)
            .strict_base64(true)
            .authenticator_attachment(Attachment::Any)
            .allow_es384(true)
            .allow_es512(true)
            .allow_rs384(true)
            .allow_rs512(true)
            .allow_rsa_pss(true);
        Ok(Self(app))
    }

    pub(super) fn webauthn(&self) -> &Webauthn {
        &self.0
    }
}

#[derive(Template)]
#[template(path = "security_passkey.html")]
struct Form {
    f: Frame,
}

/// A passkey that somebody is adding. The library does not look at whose it is.
#[derive(Serialize, Deserialize)]
struct Adding {
    user: i64,
    name: String,
    state: RegistrationState,
}

/// For the routes that `passkey.js` calls: small bodies, and answers that no cache keeps.
pub(crate) fn json(route: MethodRouter<Arc<App>>) -> MethodRouter<Arc<App>> {
    let no_store = async |mut res: Response| {
        let secret = HeaderValue::from_static("no-store");
        res.headers_mut().append(CACHE_CONTROL, secret);
        res
    };
    route
        .route_layer(DefaultBodyLimit::max(MAX_BODY))
        .route_layer(map_response(no_store))
}

fn webauthn(app: &App) -> &Webauthn {
    let passkeys = app.settings.passkeys.as_ref();
    passkeys.expect("Needs::BaseUrl").webauthn()
}

/// The options as `passkey.js` wants them.
fn options(options: &impl Serialize) -> Value {
    let mut options = json!(options);
    options["timeout"] = json!(SECONDS * 1000);
    json!({ "publicKey": options })
}

/// The answer of an authenticator, with the id of its credential. `None` when it is not one.
fn read<T: DeserializeOwned>(body: Result<Bytes, BytesRejection>) -> Option<(Vec<u8>, T)> {
    let mut sent: Value = serde_json::from_slice(&body.ok()?).ok()?;
    if sent["type"] != "public-key" || sent["rawId"] != sent["id"] {
        return None;
    }
    let id = sent["id"].take();
    let bytes = URL_SAFE_NO_PAD.decode(id.as_str()?).ok()?;
    // The library has the id among the other fields.
    let mut answer = sent["response"].take();
    answer.as_object_mut()?.insert("id".into(), id);
    Some((bytes, serde_json::from_value(answer).ok()?))
}

/// A stored passkey for the library, with its JSON.
fn stored(row: &Passkey) -> Option<(Value, PasskeyCredential)> {
    let json: Value = serde_json::from_str(&row.credential).ok()?;
    let key = STANDARD.decode(json["publicKey"].as_str()?).ok()?;
    let id = CredentialId(row.credential_id.clone());
    // The JSON leaves out a count of 0.
    let mut credential = PasskeyCredential::new(id, CosePublicKey(key), row.sign_count);
    credential.backup_eligible = Some(json["flags"]["backupEligible"].as_bool()?);
    credential.backup_state = Some(json["flags"]["backupState"].as_bool()?);
    Some((json, credential))
}

/// A new passkey as go-webauthn stores it.
fn to_store(new: &PasskeyCredential, answer: &RegistrationResponse) -> Option<String> {
    let client = URL_SAFE_NO_PAD.decode(&answer.client_data_json).ok()?;
    let object = URL_SAFE_NO_PAD.decode(&answer.attestation_object).ok()?;
    let mut json = json!({
        "id": STANDARD.encode(new.id.as_bytes()),
        "publicKey": STANDARD.encode(new.public_key_cose.as_bytes()),
        "flags": {
            "userPresent": true,
            "userVerified": true,
            "backupEligible": new.backup_eligible?,
            "backupState": new.backup_state?,
        },
        "authenticator": { "AAGUID": STANDARD.encode(new.aaguid) },
        "attestation": {
            "clientDataJSON": STANDARD.encode(&client),
            "clientDataHash": STANDARD.encode(Sha256::digest(&client)),
            "object": STANDARD.encode(&object),
        },
    });
    if new.counter > 0 {
        json["authenticator"]["signCount"] = json!(new.counter);
    }
    if !new.transports.is_empty() {
        json["transport"] = json!(new.transports);
    }
    // What browsers send when no attestation is asked for. The library does not say which format it read;
    // go-webauthn loads a passkey without it too (DV-97).
    if object.get(1..10) == Some(b"cfmtdnone") {
        json["attestationType"] = json!("none");
        json["attestationFormat"] = json!("none");
    }
    Some(json.to_string())
}

/// The reason for the log. It may hold words of the client: not many of them.
fn why(e: &passkey_auth::Error) -> String {
    e.to_string().chars().take(200).collect()
}

impl Visit {
    /// The first half of a ceremony, which works once: it is gone from the session, whatever happens
    /// next, when this returns.
    async fn ceremony<T: DeserializeOwned>(
        &self,
        app: &App,
        key: &'static str,
    ) -> Result<Option<T>, Error> {
        let Some(session) = self.session.clone() else {
            return Ok(None);
        };
        let take = app.db.write(move |tx| sessions::take(tx, &session, key));
        let state = take.await?;
        Ok(state.and_then(|state| serde_json::from_str(&state).ok()))
    }

    fn passkey_error(&self, status: StatusCode, key: &str) -> Response {
        api::error(status, &i18n::t(self.lang, key))
    }
}

/// `POST /login/passkey/begin`. Nobody says who they are: the passkey does.
pub(crate) async fn login_begin(
    State(app): Shared,
    Extension(client): Extension<Client>,
    visit: Visit,
) -> Response {
    if !app.limits.passkey.allow(client.ip, Instant::now()) {
        return api::error(StatusCode::TOO_MANY_REQUESTS, "too many attempts");
    }
    let (challenge, state) = webauthn(&app).start_authentication(&[]);
    let state = json!(state).to_string();
    let fresh = app.keys.fresh();
    let (old, new) = (visit.session.clone(), fresh.hash.clone());
    let kept = app.db.write(move |tx| {
        if let Some(session) = old {
            sessions::put(tx, &session, SIGN_IN, &state)?;
            return Ok(None);
        }
        let seconds = sessions::open(tx, &new, Timestamp::now())?;
        sessions::put(tx, &new, SIGN_IN, &state)?;
        Ok(Some(seconds))
    });
    match kept.await {
        Ok(seconds) => {
            let mut res = api::answer(StatusCode::OK, &options(&challenge));
            if let Some(seconds) = seconds {
                fresh.set(&app, &mut res, seconds);
            }
            res
        }
        Err(e) => api::failed(&e, "could not start"),
    }
}

/// `POST /login/passkey/finish`. A passkey is a whole sign-in: no password and no second step (DV-08).
pub(crate) async fn login_finish(
    State(app): Shared,
    Extension(client): Extension<Client>,
    visit: Visit,
    body: Result<Bytes, BytesRejection>,
) -> Response {
    let fail = |e: &Error| api::failed(e, "could not sign in");
    let state = match visit.ceremony(&app, SIGN_IN).await {
        Ok(state) => state.filter(|s: &AuthenticationState| !s.is_expired(SECONDS)),
        Err(e) => return fail(&e),
    };
    // Only a try that has a ceremony counts, as in Go.
    let state = state.filter(|_| app.limits.passkey.allow(client.ip, Instant::now()));
    let Some(mut state) = state else {
        return api::error(StatusCode::UNAUTHORIZED, "sign-in expired");
    };
    let refuse = |why: &str| {
        event(Level::Warn, "passkey refused", client, why);
        api::error(StatusCode::UNAUTHORIZED, "passkey not accepted")
    };
    let Some((credential, answer)) = read::<AuthenticationResponse>(body) else {
        return refuse("not the answer of an authenticator");
    };
    let fresh = app.keys.fresh();
    let (old, new) = (visit.session.clone(), fresh.hash.clone());
    let site = app.clone();
    // One transaction, so that the passkey and its count are those that were checked.
    let done = app.db.write(move |tx| {
        let row = match store::by_credential_id(tx, &credential) {
            Err(Error::NotFound(What::Passkey)) => return Ok(Err("unknown passkey".to_owned())),
            row => row?,
        };
        let Some((mut json, credential)) = stored(&row) else {
            return Ok(Err(format!("passkey {} cannot be read", row.id)));
        };
        // Without it the library takes any handle.
        state.user_handle = Some(row.user_handle);
        let checked = webauthn(&site).finish_authentication(&state, &answer, &credential);
        let seen = match checked {
            Ok(seen) => seen,
            Err(e) => return Ok(Err(why(&e))),
        };
        json["flags"]["backupState"] = json!(seen.backup_state);
        if seen.new_counter > 0 {
            json["authenticator"]["signCount"] = json!(seen.new_counter);
        }
        let id = UserId::new(row.user_id).ok_or(Error::NotFound(What::User))?;
        let (json, now) = (json.to_string(), Timestamp::now());
        if !store::touch(tx, id, row.id, &json, seen.new_counter, now)? {
            return Ok(Err("the count did not go forward".to_owned()));
        }
        let user = users::get(tx, id)?;
        let stamp = password::stamp(&user.password_hash);
        let seconds = sessions::sign_in(tx, old.as_deref(), &new, id, &stamp, now)?;
        sessions::put(tx, &new, "flash", "auth.flash.logged_in")?;
        Ok(Ok((user.email, stamp, id, seconds)))
    });
    match done.await {
        Ok(Ok((email, stamp, id, seconds))) => {
            log(Level::Info, "signed in", &[("user_id", id.get().into())]);
            let mut res = api::answer(StatusCode::OK, &json!({ "redirect": "/" }));
            fresh.set(&app, &mut res, seconds);
            visit.devices.remember(&app, &mut res, &email, &stamp);
            res
        }
        Ok(Err(why)) => refuse(&why),
        Err(e) => fail(&e),
    }
}

/// `GET /settings/security/passkeys/new`: the name and the password, then the browser asks.
pub(crate) async fn form(State(app): Shared, visit: Visit) -> Response {
    let f = visit.frame(&app).await;
    visit.page(StatusCode::OK, &Form { f })
}

/// `POST /settings/security/passkeys/begin`, with a name and the password: a stolen session must not
/// leave itself a way in.
pub(crate) async fn begin(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    visit: Visit,
    body: Result<Bytes, BytesRejection>,
) -> Answer {
    let fail = |e: Error| api::failed(&e, "could not start");
    let bad = |_| api::error(StatusCode::BAD_REQUEST, "bad request");
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let fields = api::Fields::read(body).map_err(bad)?;
    let name = fields.get("name", text).map_err(bad)?.trim().to_owned();
    let given = fields.get("password", text).map_err(bad)?;
    let unprocessable = StatusCode::UNPROCESSABLE_ENTITY;
    if name.is_empty() || name.len() > 64 {
        return Err(visit.passkey_error(unprocessable, "security.passkey.err_name"));
    }
    let right = visit.try_password(&app, &user, given).await;
    if !right.map_err(fail)? {
        return Err(visit.passkey_error(StatusCode::FORBIDDEN, "security.flash.err_password"));
    }
    let (site, owner) = (app.clone(), user.clone());
    let begun = visit.try_act(&app, &user, move |tx, session, id| {
        let list = store::list(tx, id)?;
        if list.len() as i64 >= store::MAX_PASSKEYS {
            return Ok(None);
        }
        let handle = list.last().map(|p| p.user_handle.clone());
        let handle = handle.unwrap_or_else(|| random::<32>().into());
        let known = list.iter().map(|p| CredentialId(p.credential_id.clone()));
        let known: Vec<_> = known.collect();
        let email = &owner.email;
        let (mut challenge, state) =
            webauthn(&site).start_registration(&handle, email, email, &known);
        challenge.authenticator_selection.resident_key = Some("required");
        let place = |alg| ALGORITHMS.iter().position(|a| *a == alg);
        challenge.pub_key_cred_params.sort_by_key(|p| place(p.alg));
        for (known, row) in challenge.exclude_credentials.iter_mut().zip(&list) {
            let json: Value = serde_json::from_str(&row.credential).unwrap_or_default();
            known.transports =
                serde_json::from_value(json["transport"].clone()).unwrap_or_default();
        }
        let user = owner.id;
        let adding = json!(Adding { user, name, state }).to_string();
        sessions::put(tx, session, ADD, &adding)?;
        Ok(Some(options(&challenge)))
    });
    match begun.await.map_err(fail)? {
        Some(Some(options)) => Ok(api::answer(StatusCode::OK, &options)),
        Some(None) => Err(visit.passkey_error(unprocessable, "security.passkey.err_many")),
        None => Err(api::error(StatusCode::UNAUTHORIZED, "expired")),
    }
}

/// `POST /settings/security/passkeys/finish`: keeps the new passkey.
pub(crate) async fn finish(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    Extension(client): Extension<Client>,
    visit: Visit,
    body: Result<Bytes, BytesRejection>,
) -> Answer {
    let fail = |e: Error| api::failed(&e, "could not save");
    let expired = || api::error(StatusCode::UNAUTHORIZED, "expired");
    let refuse = |why: &str| {
        event(Level::Warn, "new passkey refused", client, why);
        let status = StatusCode::UNPROCESSABLE_ENTITY;
        visit.passkey_error(status, "security.passkey.err_failed")
    };
    let adding: Option<Adding> = visit.ceremony(&app, ADD).await.map_err(fail)?;
    let adding = adding.filter(|a| a.user == user.id && !a.state.is_expired(SECONDS));
    let Adding { name, state, .. } = adding.ok_or_else(expired)?;
    let answer = read::<RegistrationResponse>(body);
    let (credential, answer) =
        answer.ok_or_else(|| refuse("not the answer of an authenticator"))?;
    let site = app.clone();
    let added = visit.try_act(&app, &user, move |tx, session, id| {
        // Two first passkeys begun together have two handles: the account keeps that of one.
        let handle = &state.user_id;
        if store::list(tx, id)?
            .iter()
            .any(|p| p.user_handle != *handle)
        {
            return Ok(Err("another user handle".to_owned()));
        }
        let new = match webauthn(&site).finish_registration(&state, &answer) {
            Ok(new) => new,
            Err(e) => return Ok(Err(why(&e))),
        };
        if new.id.as_bytes() != credential {
            return Ok(Err("another credential id".to_owned()));
        }
        let Some(json) = to_store(&new, &answer) else {
            return Ok(Err("it cannot be stored".to_owned()));
        };
        let row = store::New {
            user_handle: handle,
            credential_id: new.id.as_bytes(),
            name: &name,
            credential: &json,
            sign_count: new.counter,
        };
        store::add(tx, id, &row, Timestamp::now())?;
        sessions::put(tx, session, "flash", "security.flash.on")?;
        Ok(Ok(()))
    });
    match added.await.map_err(fail)? {
        Some(Ok(())) => {
            done("passkey added", &user);
            let to = json!({ "redirect": "/settings/sicurezza" });
            Ok(api::answer(StatusCode::OK, &to))
        }
        Some(Err(why)) => Err(refuse(&why)),
        None => Err(expired()),
    }
}

/// `POST /settings/security/passkeys/{id}/delete`, with the password.
pub(crate) async fn delete(
    State(app): Shared,
    Extension(CurrentUser(user)): Me,
    passkey: Result<Path<i64>, PathRejection>,
    visit: Visit,
    form: Posted,
) -> Answer {
    let Ok(Path(passkey)) = passkey else {
        return Ok(not_found());
    };
    let given = Fields::from(form).get("password").to_owned();
    let right = visit.password_ok(&app, &user, given).await?;
    let gone = visit.act(&app, &user, move |tx, session, id| {
        if !right {
            sessions::put(tx, session, "flash", "security.flash.err_password")?;
            return Ok(false);
        }
        match store::delete(tx, id, passkey) {
            // Not there, or of somebody else: nothing was removed, and no message says so (DV-94).
            Err(Error::NotFound(What::Passkey)) => return Ok(false),
            gone => gone?,
        }
        sessions::put(tx, session, "flash", "security.flash.off")?;
        Ok(true)
    });
    if gone.await? {
        done("passkey removed", &user);
    }
    Ok(back())
}
