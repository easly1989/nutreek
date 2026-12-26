//! Who sends a request, from the cookie of the session. The rows are in `nutreek_store::sessions`.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{CACHE_CONTROL, SET_COOKIE};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use jiff::Timestamp;
use nutreek_domain::password;
use nutreek_store::{Error, What, sessions, users};
use sha2::{Digest, Sha256};

use crate::api::CurrentUser;
use crate::layers::text;
use crate::log::{Level, log};
use crate::{App, cookies};

const COOKIE: &str = "nutreek_session";

/// `NUTREEK_SESSION_KEY` signs the cookie, so that a made-up one is refused without a look in the
/// database, and hashes the token for its row. Another key signs everyone out. Without one (only in
/// dev) the cookie is the bare token and its row has a plain hash: sessions outlive a restart there
/// too. The key also signs the cookie of `devices.rs`, which nobody gets without one.
pub(crate) struct Keys(Option<Hmac<Sha256>>);

/// A token drawn for a sign-in: the cookie for the browser and the hash for the database.
pub(crate) struct Fresh {
    cookie: String,
    pub hash: String,
}

/// The row of this browser's session, by its hash. `None`: there is none.
#[derive(Clone)]
pub(crate) struct Session(pub Option<Arc<str>>);

impl Keys {
    pub fn new(key: Option<&[u8]>) -> Self {
        Self(key.map(|k| Hmac::new_from_slice(k).expect("a key of any length")))
    }

    /// The uses of the key never give the same bytes: "row:", "cookie:" and "device:".
    pub fn mac(&self, purpose: &str, token: impl AsRef<[u8]>) -> Option<Hmac<Sha256>> {
        let mac = self.0.clone()?;
        Some(mac.chain_update(purpose).chain_update(token))
    }

    fn hash(&self, token: &str) -> String {
        let hash = match self.mac("row:", token) {
            Some(mac) => mac.finalize().into_bytes(),
            None => Sha256::digest(token),
        };
        hash.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn fresh(&self) -> Fresh {
        let token: [u8; 32] = random();
        let mut cookie = URL_SAFE_NO_PAD.encode(token);
        let hash = self.hash(&cookie);
        if let Some(mac) = self.mac("cookie:", &cookie) {
            let mac = mac.finalize().into_bytes();
            cookie = format!("{cookie}.{}", URL_SAFE_NO_PAD.encode(mac));
        }
        Fresh { cookie, hash }
    }

    /// The hash of the row for a cookie, `None` when it is not one of ours.
    fn open(&self, cookie: &str) -> Option<String> {
        if self.0.is_none() {
            return Some(self.hash(cookie));
        }
        let (token, mac) = cookie.split_once('.')?;
        let mac = URL_SAFE_NO_PAD.decode(mac).ok()?;
        // In constant time.
        self.mac("cookie:", token)?.verify_slice(&mac).ok()?;
        Some(self.hash(token))
    }
}

/// From the operating system. Without them nothing here is safe: the panic answers 500.
pub(crate) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).expect("random bytes from the operating system");
    bytes
}

impl Fresh {
    /// Gives the cookie to the browser, for the seconds the session lasts.
    pub fn set(&self, app: &App, res: &mut Response, seconds: i64) {
        set(app, res, &self.cookie, seconds);
    }
}

/// 0 seconds delete the cookie.
fn set(app: &App, res: &mut Response, cookie: &str, seconds: i64) {
    let seconds = u32::try_from(seconds).unwrap_or_default();
    let cookie = cookies::set(COOKIE, cookie, seconds, app.settings.prod);
    let headers = res.headers_mut();
    headers.append(SET_COOKIE, cookie);
    let private = HeaderValue::from_static("no-cache=\"Set-Cookie\"");
    headers.append(CACHE_CONTROL, private);
}

pub(crate) fn forget(app: &App, res: &mut Response) {
    set(app, res, "", 0);
}

/// Finds the session and its person for the guards and the handlers, and counts the use.
pub(crate) async fn load(State(app): State<Arc<App>>, mut req: Request, next: Next) -> Response {
    let cookie = cookies::get(req.headers(), COOKIE);
    // A page asks for forty files, which are the same for everybody.
    let cookie = cookie.filter(|_| !req.uri().path().starts_with("/static/"));
    let cookie = cookie.unwrap_or_default().to_owned();
    let hash: Option<Arc<str>> = app.keys.open(&cookie).map(Into::into);
    let (session, seconds) = match hash.filter(|_| !cookie.is_empty()) {
        None => (None, None),
        Some(hash) => match find(&app, hash, &mut req).await {
            Ok(found) => found,
            Err(e) => {
                log(Level::Error, "session", &[("err", e.to_string().into())]);
                let message = "Internal Server Error";
                return text(StatusCode::INTERNAL_SERVER_ERROR, message);
            }
        },
    };
    req.extensions_mut().insert(Session(session.clone()));
    let mut res = next.run(req).await;
    let theirs = |v: &HeaderValue| v.as_bytes().starts_with(COOKIE.as_bytes());
    if let (Some(hash), Some(seconds)) = (session, seconds)
        // The handler has the last word: a sign-in, a sign-out.
        && !res.headers().get_all(SET_COOKIE).iter().any(theirs)
        && stands(&app, hash).await
    {
        set(&app, &mut res, &cookie, seconds);
    }
    res
}

/// Whether the session is still there after the handler. Another tab may have ended it meanwhile, and
/// the browser has the cookie of the next one, which this one must not replace.
async fn stands(app: &App, hash: Arc<str>) -> bool {
    let get = app
        .db
        .read(move |c| sessions::get(c, &hash, Timestamp::now()));
    match get.await {
        Ok(found) => found.is_some(),
        Err(e) => {
            log(Level::Warn, "session use", &[("err", e.to_string().into())]);
            false
        }
    }
}

/// The session, and the seconds for a new cookie when its use was written down.
async fn find(
    app: &App,
    hash: Arc<str>,
    req: &mut Request,
) -> nutreek_store::Result<(Option<Arc<str>>, Option<i64>)> {
    let now = Timestamp::now();
    let row = hash.clone();
    let found = app.db.read(move |c| {
        let Some(session) = sessions::get(c, &row, now)? else {
            return Ok(None);
        };
        let user = match session.user.map(|id| users::get(c, id)) {
            None | Some(Err(Error::NotFound(What::User))) => None,
            Some(user) => Some(user?),
        };
        Ok(Some((session, user)))
    });
    let Some((session, user)) = found.await? else {
        return Ok((None, None));
    };
    let user = user.filter(|u| password::stamp(&u.password_hash) == session.stamp);
    if session.user.is_some() && user.is_none() {
        // The account is gone, or its password is another one: the session ends, with its data.
        app.db.write(move |tx| sessions::delete(tx, &hash)).await?;
        return Ok((None, None));
    }
    if let Some(user) = user {
        req.extensions_mut().insert(CurrentUser(Arc::new(user)));
    }
    let mut seconds = None;
    if session.is_stale(now) {
        let row = hash.clone();
        let done = app.db.write(move |tx| sessions::refresh(tx, &row, now));
        match done.await {
            Ok(left) => seconds = left,
            // The next request tries again.
            Err(e) => log(Level::Warn, "session use", &[("err", e.to_string().into())]),
        }
    }
    Ok((Some(hash), seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_cookies_open() {
        let keys = Keys::new(Some(&[1; 32]));
        let made = keys.fresh();
        assert_eq!(keys.open(&made.cookie).as_ref(), Some(&made.hash));
        for i in 0..made.cookie.len() {
            let mut other = made.cookie.clone().into_bytes();
            other[i] = if other[i] == b'A' { b'E' } else { b'A' };
            let other = String::from_utf8(other).unwrap();
            assert_eq!(keys.open(&other), None, "character {i}");
        }
        let (token, _) = made.cookie.split_once('.').unwrap();
        assert_eq!(token.len(), 43);
        for cookie in ["", token, &format!("{token}."), &made.hash] {
            assert_eq!(keys.open(cookie), None, "{cookie}");
        }
        assert_eq!(Keys::new(Some(&[2; 32])).open(&made.cookie), None);

        // In dev, without a key.
        let plain = Keys::new(None);
        let made = plain.fresh();
        assert_eq!(made.cookie.len(), 43);
        assert_eq!(plain.open(&made.cookie), Some(made.hash));
    }
}
