//! axum with every route of the app, against what chi answers (oracle/router makes and checks
//! router.json): the mounting of the routes and the layers of the server around stand-in handlers.

use std::collections::{BTreeMap, BTreeSet};
use std::future::{Ready, ready};
use std::io::Read;

use axum::Router;
use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{RawPathParams, Request};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{Next, from_fn, map_response};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, any, get, on};
use nutreek_web::Proxies;
use tower::ServiceExt as _;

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

/// Method and chi pattern of every route.
fn routes() -> impl Iterator<Item = (&'static str, &'static str)> {
    let lines = include_str!("../../../../contract/routes.tsv").lines();
    let lines = lines.filter(|l| !l.starts_with('#') && !l.starts_with("method"));
    lines.map(|line| {
        let mut parts = line.split('\t');
        (parts.next().unwrap(), parts.next().unwrap())
    })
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

/// The server's own mounting and layers, around the stand-ins.
fn app() -> Router {
    let build = |method: &str, path: &str, pattern: &str| {
        let handler = named(path, pattern);
        match method {
            "GET" => on(MethodFilter::GET, handler),
            "POST" => on(MethodFilter::POST, handler),
            "*" => any(handler),
            _ => panic!("{method} {path}"),
        }
    };
    let kind = |kind| get(async move || ([(header::CONTENT_TYPE, kind)], "short"));
    let router = nutreek_web::assemble(routes(), build, |api| {
        // The stand-in for the 404 page, inside the guard.
        api.fallback(not_found).layer(from_fn(guard))
    });
    let router = router
        .route("/probe/html", kind("text/html; charset=utf-8"))
        .route("/probe/json", kind("application/json"))
        .route("/probe/image", kind("image/png"))
        .route("/probe/panic", get(async || -> () { panic!("probe") }))
        .fallback(not_found);
    nutreek_web::wrap(router, &Proxies::default()).layer(map_response(async |res: Response| {
        ([("x-before", "yes")], res)
    }))
}

async fn send(
    app: &Router,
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

/// What every answer has, the ones that are no page too.
#[tokio::test]
async fn headers_of_every_answer() {
    let app = app();
    let ask =
        async |build: &dyn Fn(axum::http::request::Builder) -> axum::http::request::Builder| {
            let req = build(Request::builder()).body(Body::empty()).unwrap();
            app.clone().oneshot(req).await.unwrap()
        };
    for path in ["/probe/html", "/none", "/probe/panic", "/api/v1/me"] {
        let res = ask(&|r| r.uri(path)).await;
        let get = |name| res.headers()[name].to_str().unwrap();
        assert_eq!(get("x-frame-options"), "DENY");
        assert_eq!(get("x-content-type-options"), "nosniff");
        assert_eq!(get("referrer-policy"), "strict-origin-when-cross-origin");
        assert_eq!(get("permissions-policy"), "camera=(self), microphone=()");
        let policy = "default-src 'self'; script-src 'self' 'unsafe-inline' 'wasm-unsafe-eval'; \
                      style-src 'self' 'unsafe-inline'; img-src 'self' data: \
                      https://images.openfoodfacts.org; font-src 'self'";
        assert_eq!(get("content-security-policy"), policy);
        assert_eq!(get("x-nutreek-build").len(), 12);
        assert_eq!(get("x-request-id").len(), 16);
    }
    let id = async |id: &str| {
        let res = ask(&|r| r.uri("/none").header("x-request-id", id)).await;
        res.headers()["x-request-id"].to_str().unwrap().to_owned()
    };
    assert_eq!(id("from-a_proxy1").await, "from-a_proxy1");
    assert_ne!(id("a b").await, "a b");

    let gzip =
        |r: axum::http::request::Builder| r.uri("/probe/html").header("accept-encoding", "gzip");
    assert!(ask(&gzip).await.headers().contains_key("content-encoding"));
    let range = ask(&|r| gzip(r).header("range", "bytes=0-1")).await;
    assert!(!range.headers().contains_key("content-encoding"));

    let size = async |n: u64| {
        ask(&|r| r.uri("/none").header("content-length", n))
            .await
            .status()
    };
    assert_eq!(size((10 << 20) + (64 << 10)).await, 404);
    assert_eq!(size((10 << 20) + (64 << 10) + 1).await, 413);
}
