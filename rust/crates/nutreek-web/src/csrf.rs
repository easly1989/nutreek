//! Requests that change something must come from our own pages (specs/auth.md). As Go's nosurf: a
//! token in a cookie, and the same one, masked, in the form or in a header.

use std::error::Error;
use std::iter::successors;
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::extract::{FromRequest as _, MatchedPath, Multipart, Request, State};
use axum::http::header::{CONTENT_TYPE, HOST, ORIGIN, REFERER, SET_COOKIE};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::Response;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use http_body_util::LengthLimitError;
use sha2::{Digest, Sha256};

use crate::api::CurrentUser;
use crate::layers::{MAX_BODY, SMALL_BODY, bearer, capped, log_path, not_found, text, too_large};
use crate::log::{Level, log};
use crate::session::random;
use crate::{App, Client, cookies};

/// The cookie, and the field of a form.
const NAME: &str = "csrf_token";
const HOURS: u32 = 12;

/// The routes that take a file.
const UPLOADS: [&str; 2] = ["/recipes/{id}/photo", "/week/{start}/import"];

#[derive(Clone, Copy)]
pub(crate) struct Token([u8; 32]);

impl Token {
    /// For a page: other characters each time, or the compressed size would give it away.
    pub fn masked(self) -> String {
        let pad: [u8; 32] = random();
        STANDARD.encode([pad, xor(pad, self.0)].concat())
    }

    fn matches(self, sent: &str) -> bool {
        let sent = STANDARD.decode(sent).unwrap_or_default();
        let Some((pad, rest)) = sent.split_first_chunk::<32>() else {
            return false;
        };
        // The digests are compared: how long that takes says nothing of the token.
        <[u8; 32]>::try_from(rest)
            .is_ok_and(|rest| Sha256::digest(xor(*pad, rest)) == Sha256::digest(self.0))
    }
}

fn xor(a: [u8; 32], b: [u8; 32]) -> [u8; 32] {
    std::array::from_fn(|i| a[i] ^ b[i])
}

/// Refuses every request that is not a read and has no token. The two exemptions use no cookie: the
/// token routes of `/admin`, and `/api/v1` with a Bearer token (DV-01). It also limits every body,
/// also those: looking for the token in a form means to hold all of it.
pub(crate) async fn check(State(app): State<Arc<App>>, mut req: Request, next: Next) -> Response {
    let known = cookies::get(req.headers(), NAME);
    let known = known.and_then(|v| STANDARD.decode(v).ok()?.try_into().ok());
    let token = Token(known.unwrap_or_else(random));
    req.extensions_mut().insert(token);

    let path = req.uri().path();
    let read = [Method::GET, Method::HEAD, Method::OPTIONS, Method::TRACE];
    let admin = path
        .strip_prefix("/admin/")
        .is_some_and(|rest| !rest.contains('/'));
    let api = path.starts_with("/api/v1/") && bearer(req.headers()).is_some();
    let exempt = read.contains(req.method()) || admin || api;
    let line = (log_path(path), req.method().to_string());
    let limit = limit(&req);
    let checked = match capped(req, limit.unwrap_or(SMALL_BODY)) {
        Err(refusal) => Err(refusal),
        Ok(req) if exempt => Ok(req),
        Ok(req) => {
            let checked = verify(req, token, known.is_some(), limit).await;
            checked.map_err(|refusal| refusal.answer(line))
        }
    };
    let mut res = match checked {
        Ok(req) => next.run(req).await,
        Err(refusal) => refusal,
    };
    if known.is_none() {
        let value = STANDARD.encode(token.0);
        let cookie = cookies::set(NAME, &value, HOURS * 3600, app.settings.prod);
        res.headers_mut().append(SET_COOKIE, cookie);
    }
    res
}

/// The most bytes a body may have here, `None` for an address that does not exist: its body is not
/// looked at.
fn limit(req: &Request) -> Option<usize> {
    let route = req.extensions().get::<MatchedPath>()?;
    let signed_in = req.extensions().get::<CurrentUser>().is_some();
    if signed_in && req.method() == Method::POST && UPLOADS.contains(&route.as_str()) {
        return Some(MAX_BODY);
    }
    Some(SMALL_BODY)
}

#[derive(Debug, PartialEq)]
enum Refusal {
    Because(&'static str),
    TooLarge,
    /// Nothing would run there, whatever token the body has.
    NoAddress,
    /// The body did not arrive in time, or the client left.
    Cut,
}

impl Refusal {
    fn answer(self, (path, method): (String, String)) -> Response {
        let why = match self {
            Self::Because(why) => why,
            Self::TooLarge => return too_large(),
            Self::NoAddress => return not_found(),
            Self::Cut => return text(StatusCode::REQUEST_TIMEOUT, "Request Timeout"),
        };
        let fields = [
            ("path", path.into()),
            ("method", method.into()),
            ("reason", why.into()),
        ];
        log(Level::Warn, "csrf failure", &fields);
        text(StatusCode::FORBIDDEN, "CSRF verification failed")
    }
}

/// Gives the request back with its whole body. The body is read last, and up to `limit`: until then
/// anybody can have sent it, since the cookie may be made up. Without a limit it is not read.
async fn verify(
    req: Request,
    token: Token,
    has_cookie: bool,
    limit: Option<usize>,
) -> Result<Request, Refusal> {
    let https = req.extensions().get::<Client>().is_some_and(|c| c.https);
    if !same_origin(req.headers(), https) {
        return Err(Refusal::Because("another origin"));
    }
    if !has_cookie {
        return Err(Refusal::Because("no cookie"));
    }
    let answer = |sent: &str| {
        if token.matches(sent) {
            Ok(())
        } else {
            Err(Refusal::Because("wrong token"))
        }
    };
    let header = req.headers().get("x-csrf-token");
    if let Some(sent) = header.filter(|v| !v.is_empty()) {
        answer(sent.to_str().unwrap_or_default())?;
        return Ok(req);
    }
    let limit = limit.ok_or(Refusal::NoAddress)?;
    let (parts, body) = req.into_parts();
    let body = to_bytes(body, limit).await.map_err(|e| {
        let mut causes = successors(Some(&e as &dyn Error), |&e| e.source());
        if causes.any(|e| e.is::<LengthLimitError>()) {
            Refusal::TooLarge
        } else {
            Refusal::Cut
        }
    })?;
    let copy = Request::from_parts(parts.clone(), Body::from(body.clone()));
    let sent = field(copy).await;
    answer(&sent.ok_or(Refusal::Because("no token"))?)?;
    Ok(Request::from_parts(parts, Body::from(body)))
}

/// The first one in a form of either kind.
async fn field(req: Request) -> Option<String> {
    let kind = req.headers().get(CONTENT_TYPE)?.to_str().ok()?;
    if kind.starts_with("multipart/") {
        let mut form = Multipart::from_request(req, &()).await.ok()?;
        while let Some(field) = form.next_field().await.ok()? {
            if field.name() == Some(NAME) && field.file_name().is_none() {
                return field.text().await.ok();
            }
        }
        return None;
    }
    if !kind.starts_with("application/x-www-form-urlencoded") {
        return None;
    }
    // One pair at a time: a list of them all can be 25 times the size of the body.
    let body = to_bytes(req.into_body(), usize::MAX).await.ok()?;
    let found = form_urlencoded::parse(&body).find(|(name, _)| name == NAME);
    found.map(|(_, value)| value.into_owned())
}

/// What the browser says of where the request comes from; nothing at all is a refusal.
fn same_origin(headers: &HeaderMap, https: bool) -> bool {
    let get = |name| headers.get(name).and_then(|v| v.to_str().ok());
    if get("sec-fetch-site".parse().expect("a header name")) == Some("same-origin") {
        return true;
    }
    let from = get(ORIGIN).filter(|o| !o.is_empty() && *o != "null");
    let from = from.or(get(REFERER)).unwrap_or_default();
    let from = from.parse::<Uri>().unwrap_or_default();
    let ours = (Some(if https { "https" } else { "http" }), get(HOST));
    (from.scheme_str(), from.authority().map(|a| a.as_str())) == ours
}

#[cfg(test)]
mod tests {
    use axum::extract::DefaultBodyLimit;

    use super::*;

    #[test]
    fn a_token_is_masked() {
        let token = Token([7; 32]);
        let (a, b) = (token.masked(), token.masked());
        assert!(a != b && token.matches(&a) && token.matches(&b));
        assert!(!Token([8; 32]).matches(&a));
        // The one of the cookie is no token of a form.
        for sent in [&*STANDARD.encode([7; 32]), "", "?", &a[..a.len() - 4]] {
            assert!(!token.matches(sent), "{sent}");
        }
    }

    #[test]
    fn origins() {
        let ours = "http://a.example:8080";
        for (header, value, https, want) in [
            ("sec-fetch-site", "same-origin", false, true),
            ("sec-fetch-site", "same-site", false, false),
            ("origin", ours, false, true),
            ("origin", ours, true, false),
            ("origin", "https://a.example:8080", true, true),
            ("origin", "http://a.example", false, false),
            ("origin", "http://a.example:8080.evil.example", false, false),
            ("origin", "null", false, false),
            ("referer", "http://a.example:8080/login?a=b", false, true),
            (
                "referer",
                "http://evil.example/a.example:8080",
                false,
                false,
            ),
            (
                "referer",
                "http://a.example:8080@evil.example/",
                false,
                false,
            ),
            ("x-other", "", false, false),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(HOST, "a.example:8080".parse().unwrap());
            headers.insert(header, value.parse().unwrap());
            assert_eq!(same_origin(&headers, https), want, "{header}: {value}");
        }
        let mut headers = HeaderMap::new();
        headers.insert(HOST, "a.example".parse().unwrap());
        headers.insert(ORIGIN, "null".parse().unwrap());
        headers.insert(REFERER, "http://a.example/login".parse().unwrap());
        assert!(same_origin(&headers, false));
        headers.insert(ORIGIN, "http://evil.example".parse().unwrap());
        assert!(!same_origin(&headers, false), "the origin counts first");
        headers.clear();
        assert!(!same_origin(&headers, false), "no host, no origin");
    }

    fn post(kind: &str, body: Vec<u8>) -> Request {
        let req = Request::post("http://a.example/x")
            .header(HOST, "a.example")
            .header(ORIGIN, "http://a.example")
            .header(CONTENT_TYPE, kind);
        let mut req = req.body(Body::from(body)).unwrap();
        DefaultBodyLimit::disable().apply(&mut req);
        req
    }

    /// A photo as big as the limit allows, and the form around it.
    #[tokio::test]
    async fn the_handler_gets_the_body_that_was_read() {
        let token = Token(random());
        let masked = token.masked();
        let head = "--b\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"csrf_token\"\r\n\r\n";
        let photo = [head.as_bytes(), &vec![0xff; 10 << 20]].concat();
        let field = format!(
            "\r\n--b\r\nContent-Disposition: form-data; name=\"{NAME}\"\r\n\r\n{masked}\r\n--b--\r\n"
        );
        let form = [&photo[..], field.as_bytes()].concat();
        let escaped = masked.replace('+', "%2B").replace('=', "%3D");
        let plain = format!("a=1&{NAME}={escaped}&{NAME}=x").into_bytes();
        let kind = "multipart/form-data; boundary=b";
        for (kind, body) in [
            (kind, form.clone()),
            ("application/x-www-form-urlencoded", plain.clone()),
        ] {
            let req = verify(post(kind, body.clone()), token, true, Some(MAX_BODY)).await;
            let back = to_bytes(req.unwrap().into_body(), usize::MAX)
                .await
                .unwrap();
            assert!(back == body, "{kind}");
        }

        let refused = async |req, cookie| {
            let checked = verify(req, token, cookie, Some(MAX_BODY)).await;
            checked.unwrap_err()
        };
        let no_token = Refusal::Because("no token");
        let photo = [&photo[..], b"\r\n--b--\r\n"].concat();
        assert_eq!(refused(post(kind, photo), true).await, no_token);
        assert_eq!(refused(post("text/plain", plain), true).await, no_token);
        let other = post(kind, form.clone());
        assert_eq!(refused(other, false).await, Refusal::Because("no cookie"));
        let big = [form, vec![b' '; 64 << 10]].concat();
        assert_eq!(refused(post(kind, big), true).await, Refusal::TooLarge);
        // The header counts first.
        let mut req = post("text/plain", Vec::new());
        let header = Token([0; 32]).masked().parse().unwrap();
        req.headers_mut().insert("x-csrf-token", header);
        assert_eq!(refused(req, true).await, Refusal::Because("wrong token"));
    }
}
