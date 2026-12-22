//! axum with every route of the app, against what chi answers (oracle/router makes and checks
//! router.json). What P09 has to copy into the server is in `routes` and `app`.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::future::{Ready, ready};
use std::io::Read;

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{RawPathParams, Request};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn, map_response};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, MethodRouter, any, get};
use tower::{Layer, Service, ServiceExt as _, util::MapRequestLayer};
use tower_http::CompressionLevel;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::compression::{CompressionLayer, Predicate};

#[derive(serde::Deserialize)]
struct Recording {
    routes: Vec<String>,
    responses: Vec<Probe>,
}

#[derive(serde::Deserialize)]
struct Probe {
    target: String,
    accept_encoding: String,
    status: u16,
    headers: BTreeMap<String, Vec<String>>,
    body: String,
}

/// The methods of every path, in the syntax of axum, each with the chi pattern that answers it.
fn routes() -> BTreeMap<String, BTreeMap<String, String>> {
    let mut paths: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for line in include_str!("../../../../contract/routes.tsv").lines() {
        let [method, pattern, _, _, _] = line.split('\t').collect::<Vec<_>>()[..] else {
            continue;
        };
        if method == "method" {
            continue;
        }
        // axum has no regular expressions: the only one in the app is a list of names.
        let expanded = match pattern.split_once("{section:(") {
            Some((before, names)) => {
                let names = names.trim_end_matches(")}").split('|');
                names.map(|name| format!("{before}{name}")).collect()
            }
            None => vec![pattern.replace('*', "{*path}")],
        };
        for path in expanded {
            let methods = paths.entry(path).or_default();
            methods.insert(method.to_owned(), pattern.to_owned());
        }
    }
    // chi tries `/recipes/{id}` when `/recipes/new` lacks the method; axum answers 405.
    let all = paths.clone();
    for (path, methods) in &mut paths {
        for (general, more) in &all {
            if general != path && covers(general, path) {
                for (method, pattern) in more {
                    methods.entry(method.clone()).or_insert(pattern.clone());
                }
            }
        }
    }
    paths
}

/// Whether `general` has a parameter where `path` has a name, and is otherwise the same.
fn covers(general: &str, path: &str) -> bool {
    general.split('/').count() == path.split('/').count()
        && general
            .split('/')
            .zip(path.split('/'))
            .all(|(g, p)| g == p || (g.starts_with('{') && !g.starts_with("{*")))
}

/// A stand-in that names its route and its parameters.
fn named(
    path: &str,
    pattern: &str,
) -> impl Fn(RawPathParams) -> Ready<String> + Clone + Send + Sync + 'static + use<> {
    let mut start = pattern.to_owned();
    // Names that were parameters in chi.
    for (name, value) in pattern.split('/').zip(path.split('/')) {
        if name.starts_with('{') && !value.starts_with('{') {
            let name = name.trim_matches(['{', '}']).split(':').next().unwrap();
            start += &format!(" {name}={value}");
        }
    }
    move |params| {
        let mut out = start.clone();
        for (name, value) in params.iter().filter(|(name, _)| *name != "path") {
            out += &format!(" {name}={value}");
        }
        ready(out)
    }
}

/// Go compresses these types whatever the size of the body.
#[derive(Clone)]
struct Text;

impl Predicate for Text {
    fn should_compress<B: axum::body::HttpBody>(&self, res: &axum::http::Response<B>) -> bool {
        let kind = res.headers().get(header::CONTENT_TYPE);
        let kind = kind.and_then(|v| v.to_str().ok()).unwrap_or_default();
        ["text/html", "application/json"].contains(&kind.split(';').next().unwrap())
    }
}

/// Stands for the API token: a request without "?key" is refused.
async fn guard(req: Request, next: Next) -> Response {
    if req.uri().query() == Some("key") {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, "no key\n").into_response()
    }
}

async fn not_found() -> (StatusCode, &'static str) {
    (StatusCode::NOT_FOUND, "the 404 page")
}

/// One slash at the end does not count (chi's StripSlashes): no redirect.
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

trait App: Service<Request, Response = Response, Error = Infallible, Future: Send> {}
impl<S: Service<Request, Response = Response, Error = Infallible, Future: Send>> App for S {}

fn app() -> impl App + Clone {
    let mut pages = Router::new();
    let mut api = Router::new();
    for (path, methods) in routes() {
        let mut route = MethodRouter::new();
        for (method, pattern) in &methods {
            let handler = named(&path, pattern);
            route = match method.as_str() {
                "GET" => route.on(MethodFilter::GET, handler),
                "POST" => route.on(MethodFilter::POST, handler),
                "*" => any(handler),
                _ => panic!("{method} {path}"),
            };
        }
        match path.strip_prefix("/api/v1") {
            Some(rest) => api = api.route(rest, route),
            None => pages = pages.route(&path, route),
        }
    }
    let kind = |kind| get(async move || ([(header::CONTENT_TYPE, kind)], "short"));
    let cookie = || {
        map_response(async |mut res: Response| {
            let vary = HeaderValue::from_static("Cookie");
            res.headers_mut().append(header::VARY, vary);
            res
        })
    };
    let router = pages
        .route("/probe/html", kind("text/html; charset=utf-8"))
        .route("/probe/json", kind("application/json"))
        .route("/probe/image", kind("image/png"))
        .route("/probe/panic", get(async || -> () { panic!("probe") }))
        // The fallback of `nest` has to be set again for the guard to cover it.
        .nest("/api/v1", api.fallback(not_found).layer(from_fn(guard)))
        .fallback(not_found)
        // Inside the other layers, so that a 500 has their headers as in Go.
        .layer(CatchPanicLayer::custom(|_| {
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }))
        .layer(cookie())
        .layer(cookie())
        .layer(
            CompressionLayer::new()
                .quality(CompressionLevel::Precise(5))
                .compress_when(Text),
        )
        .layer(map_response(async |res: Response| {
            ([("x-before", "yes")], res)
        }));
    // Around the router: a layer added to it runs after the route is chosen.
    MapRequestLayer::new(strip_slash).layer(router)
}

async fn send(
    app: &(impl App + Clone),
    method: &str,
    target: &str,
    encoding: &str,
) -> (StatusCode, HeaderMap, Bytes) {
    let mut req = Request::builder().method(method).uri(target);
    if !encoding.is_empty() {
        req = req.header(header::ACCEPT_ENCODING, encoding);
    }
    let res = app
        .clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (head, body) = res.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap();
    (head.status, head.headers, body)
}

fn recording() -> Recording {
    serde_json::from_str(include_str!("router.json")).unwrap()
}

/// The three deviations are the whole difference.
#[tokio::test]
async fn routes_answer_as_chi() {
    let app = app();
    let mut wrong = Vec::new();
    let mut head = 0;
    for line in recording().routes {
        let [method, target, status, allow, body] = line.split('\t').collect::<Vec<_>>()[..] else {
            panic!("{line}");
        };
        let mut want = (status.to_owned(), allow.to_owned(), body.to_owned());

        // Deviation 1: HEAD is answered as GET, without the body; chi answers 405.
        let mut allow: BTreeSet<_> = allow.split(',').filter(|m| !m.is_empty()).collect();
        if allow.contains("GET") {
            if method == "HEAD" {
                head += 1;
                want = ("OK".into(), String::new(), String::new());
            } else {
                allow.insert("HEAD");
                want.1 = allow.into_iter().collect::<Vec<_>>().join(",");
            }
        }
        // Deviation 2: a parameter is always decoded; chi leaves it as sent when it has an escape
        // that Go would not write itself.
        want.2 = want.2.replace("%2F", "/").replace("%41", "A");

        let (status, headers, body) = send(&app, method, target, "").await;
        // Deviation 3: a refusal of the guard says which methods the route has.
        let refused = status == StatusCode::UNAUTHORIZED;
        let allow = headers.get(header::ALLOW).filter(|_| !refused);
        let allow = allow.map_or("", |v| v.to_str().unwrap());
        let allow: BTreeSet<_> = allow.split(',').filter(|m| !m.is_empty()).collect();
        let got = (
            status.canonical_reason().unwrap().to_owned(),
            allow.into_iter().collect::<Vec<_>>().join(","),
            String::from_utf8(body.to_vec()).unwrap().trim().to_owned(),
        );
        if got != want {
            wrong.push(format!("{method} {target}: got {got:?}, want {want:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(head > 50, "only {head} GET routes were asked with HEAD");
}

/// The three deviations are the whole difference.
#[tokio::test]
async fn middleware_answers_as_chi() {
    let app = app();
    let mut wrong = Vec::new();
    for mut probe in recording().responses {
        if ["/probe/html", "/probe/json"].contains(&&*probe.target) {
            // Deviation 1: a text says that it depends on Accept-Encoding also when it is not
            // compressed; chi does not.
            let vary = ["Cookie", "Cookie", "accept-encoding"];
            let vary = vary.map(str::to_owned).to_vec();
            probe.headers.insert("vary".into(), vary);
            // Deviation 2: "q=0" is a refusal and "*" accepts gzip; chi reads neither.
            // Deviation 3: no deflate, which browsers ask for together with gzip.
            if ["gzip;q=0", "deflate", "*"].contains(&&*probe.accept_encoding) {
                probe.body = "short".into();
                probe.headers.remove("content-encoding");
            }
            if probe.accept_encoding == "*" {
                let gzip = vec!["gzip".to_owned()];
                probe.headers.insert("content-encoding".into(), gzip);
            }
        }
        let (status, headers, body) =
            send(&app, "GET", &probe.target, &probe.accept_encoding).await;
        let mut got: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for name in probe
            .headers
            .keys()
            .map(String::as_str)
            .chain(["content-encoding"])
        {
            let values = headers.get_all(name).iter();
            let values: Vec<_> = values.map(|v| v.to_str().unwrap().to_owned()).collect();
            if !values.is_empty() {
                got.insert(name.to_owned(), values);
            }
        }
        let body = if got.contains_key("content-encoding") {
            let mut out = String::new();
            let mut gz = flate2::read::GzDecoder::new(&body[..]);
            gz.read_to_string(&mut out).unwrap();
            out
        } else {
            String::from_utf8(body.to_vec()).unwrap()
        };
        if (status.as_u16(), &got, &body) != (probe.status, &probe.headers, &probe.body) {
            wrong.push(format!(
                "{} {:?}: got {status} {got:?} {body:?}, Go {} {:?} {:?}",
                probe.target, probe.accept_encoding, probe.status, probe.headers, probe.body
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
