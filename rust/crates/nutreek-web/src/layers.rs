//! What happens around every request, whatever its route.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::body::{Body, HttpBody as _};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Request, State};
use axum::http::header::{
    ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, HeaderName, HeaderValue, LOCATION, RANGE,
    REFERRER_POLICY, VARY,
};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{Next, from_fn, from_fn_with_state, map_response};
use axum::response::{IntoResponse, Response};
use http_body_util::Limited;
use tower::{Layer as _, util::MapRequestLayer};
use tower_http::CompressionLevel;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::compression::{CompressionLayer, Predicate};

use crate::log::{Level, log};
use crate::{Client, Proxies, assets};

/// The biggest body of all: a photo of 10 MiB and the rest of its form. Only the routes that take a
/// file go up to it, for who is signed in (DV-44, `csrf.rs`).
pub(crate) const MAX_BODY: usize = (10 << 20) + (64 << 10);
/// The biggest one of the other requests.
pub(crate) const SMALL_BODY: usize = 1 << 20;

const HEADERS: [(&str, &str); 5] = [
    ("x-frame-options", "DENY"),
    ("x-content-type-options", "nosniff"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    // The scanner of the pickers; its WebAssembly is why the policy below has 'wasm-unsafe-eval'.
    ("permissions-policy", "camera=(self), microphone=()"),
    (
        "content-security-policy",
        "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; \
         style-src 'self' 'unsafe-inline'; img-src 'self' data: https://images.openfoodfacts.org; \
         font-src 'self'",
    ),
];

/// Puts the layers around the routes, in the order of internal/app/router.go.
pub fn wrap(routes: Router, proxies: &Proxies) -> Router {
    let panic = || CatchPanicLayer::custom(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    let app = routes
        // Inside the others, so that a 500 has their headers and a line in the log.
        .layer(panic())
        .layer(from_fn(log_request))
        .layer(map_response(vary_by_cookie))
        .layer(
            CompressionLayer::new()
                .quality(CompressionLevel::Precise(5))
                .compress_when(Text),
        )
        // axum's own limit, 2 MiB: those of `csrf.rs` and `shell` hold.
        .layer(DefaultBodyLimit::disable())
        .layer(from_fn_with_state(Arc::new(proxies.clone()), shell));
    // Around the router: a layer added to it runs after the route is chosen.
    let app = MapRequestLayer::new(strip_slash).layer(app);
    // For a panic in the layers above.
    Router::new().fallback_service(app).layer(panic())
}

/// One slash at the end does not count: no redirect.
fn strip_slash(mut req: Request) -> Request {
    let path = req.uri().path();
    if path.len() > 1
        && let Some(path) = path.strip_suffix('/')
    {
        let query = req.uri().query().map(|q| format!("?{q}"));
        let target = format!("{path}{}", query.unwrap_or_default());
        // A path that was valid is valid without its last slash, "//" included.
        if let Ok(uri) = target.parse() {
            *req.uri_mut() = uri;
        }
    }
    req
}

/// Finds the client, limits the body, and sets the headers every answer has.
async fn shell(State(proxies): State<Arc<Proxies>>, mut req: Request, next: Next) -> Response {
    let peer = req.extensions().get::<ConnectInfo<std::net::SocketAddr>>();
    // An address nobody trusts when there is no connection.
    let peer = peer.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |p| p.0.ip());
    let client = Client::new(peer, req.headers(), &proxies);
    req.extensions_mut().insert(client);

    let id = req.headers().get("x-request-id").filter(|v| is_id(v));
    let id = id.cloned().unwrap_or_else(new_id);
    req.extensions_mut().insert(RequestId(id.clone()));

    // A range is of the file, not of its gzip.
    if req.headers().contains_key(RANGE) {
        req.headers_mut().remove(ACCEPT_ENCODING);
    }
    let mut res = match capped(req, MAX_BODY) {
        Ok(req) => next.run(req).await,
        Err(refusal) => refusal,
    };

    let headers = res.headers_mut();
    for (name, value) in HEADERS {
        let (name, value) = (
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
        // The pages of a reset link have their own policy for the referrer.
        if name == REFERRER_POLICY {
            headers.entry(name).or_insert(value);
        } else {
            headers.insert(name, value);
        }
    }
    // A page left open across an update learns of it from its next request.
    if let Ok(build) = HeaderValue::from_str(&assets::VERSION) {
        headers.insert("x-nutreek-build", build);
    }
    headers.insert("x-request-id", id);
    res
}

/// The request with a body that ends in an error after `max` bytes; refused at once when it declares
/// more.
pub(crate) fn capped(req: Request, max: usize) -> Result<Request, Response> {
    let length = req.headers().get(CONTENT_LENGTH);
    let length = length.and_then(|v| v.to_str().ok()?.parse::<usize>().ok());
    if length.is_some_and(|n| n > max) {
        return Err(too_large());
    }
    Ok(req.map(|body| Body::new(Limited::new(body, max))))
}

pub(crate) fn too_large() -> Response {
    text(StatusCode::PAYLOAD_TOO_LARGE, "Request Entity Too Large")
}

#[derive(Clone)]
struct RequestId(HeaderValue);

/// The id a proxy gave ends in the log: only a short one of harmless characters is kept.
fn is_id(v: &HeaderValue) -> bool {
    let harmless = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    (1..=64).contains(&v.len()) && v.as_bytes().iter().all(harmless)
}

fn new_id() -> HeaderValue {
    // It only tells the lines of the log apart: without random bytes all are 0.
    let id = getrandom::u64().unwrap_or_default();
    HeaderValue::from_str(&format!("{id:016x}")).expect("hexadecimal digits")
}

/// Every page depends on the session and on the CSRF token, and Go says so once for each. A
/// handler that sets `Vary` has the last word.
async fn vary_by_cookie(mut res: Response) -> Response {
    let headers = res.headers_mut();
    if !headers.contains_key(VARY) {
        headers.append(VARY, HeaderValue::from_static("Cookie"));
        headers.append(VARY, HeaderValue::from_static("Cookie"));
    }
    res
}

/// The types Go compresses, whatever the size of the body.
#[derive(Clone)]
struct Text;

impl Predicate for Text {
    fn should_compress<B: axum::body::HttpBody>(&self, res: &axum::http::Response<B>) -> bool {
        let kind = res.headers().get(CONTENT_TYPE);
        let kind = kind.and_then(|v| v.to_str().ok()).unwrap_or_default();
        [
            "text/html",
            "text/css",
            "text/javascript",
            "application/javascript",
            "application/json",
            "image/svg+xml",
        ]
        .contains(&kind.split(';').next().unwrap_or_default())
    }
}

/// The bytes are those before the compression.
async fn log_request(req: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = req.method().to_string();
    let path = log_path(req.uri().path());
    let id = req.extensions().get::<RequestId>();
    let id = id.and_then(|id| Some(id.0.to_str().ok()?.to_owned()));
    let res = next.run(req).await;
    let fields = [
        ("method", method.into()),
        ("path", path.into()),
        ("status", res.status().as_u16().into()),
        ("bytes", res.body().size_hint().exact().into()),
        ("duration_ms", (start.elapsed().as_millis() as u64).into()),
        ("request_id", id.into()),
    ];
    log(Level::Info, "http", &fields);
    res
}

/// The token of a reset link is not written in the log.
pub(crate) fn log_path(path: &str) -> String {
    let path = if path.starts_with("/reset/") {
        "/reset/…"
    } else {
        path
    };
    path.to_owned()
}

pub(crate) fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get("authorization")?.to_str().ok()?;
    value.strip_prefix("Bearer ").filter(|t| !t.is_empty())
}

/// A message as Go's `http.Error` sends it.
pub(crate) fn text(status: StatusCode, message: &str) -> Response {
    (status, format!("{message}\n")).into_response()
}

pub(crate) fn not_found() -> Response {
    text(StatusCode::NOT_FOUND, "404 page not found")
}

/// Goes on with a GET, as after a form. `to` is a path of this app, or the page of the
/// sign-in provider.
pub(crate) fn see_other(to: &str) -> Response {
    match HeaderValue::from_str(to) {
        Ok(to) => (StatusCode::SEE_OTHER, [(LOCATION, to)]).into_response(),
        Err(_) => (StatusCode::SEE_OTHER, [(LOCATION, "/")]).into_response(),
    }
}

#[test]
fn what_ends_in_the_log() {
    assert_eq!(log_path("/reset/a-made-up-token"), "/reset/…");
    assert_eq!(log_path("/recipes/7"), "/recipes/7");
    for (id, good) in [("aZ09-_", true), ("", false), ("a b", false), ("à", false)] {
        assert_eq!(
            is_id(&HeaderValue::from_bytes(id.as_bytes()).unwrap()),
            good,
            "{id:?}"
        );
    }
    let long = "a".repeat(65);
    assert!(!is_id(&long.parse().unwrap()));
    assert_eq!(new_id().len(), 16);
}
