use std::collections::BTreeSet;
use std::time::Duration;

use axum::body::{Body, to_bytes};
use nutreek_domain::format::Lang;
use nutreek_store::{Db, Options};
use tempfile::TempDir;
use tower::ServiceExt as _;

use super::*;
use crate::{Limiter, Limiters};

const TOKEN: &str = "a made-up admin token";

/// Method, pattern, guards and settings of the routes of the normal build.
fn contract() -> Vec<[&'static str; 4]> {
    let lines = include_str!("../../../../../contract/routes.tsv").lines();
    let rows = lines.filter(|l| !l.starts_with('#') && !l.starts_with("method"));
    let rows = rows.map(|l| l.split('\t').collect::<Vec<_>>());
    rows.filter(|r| r[3] != "only")
        .map(|r| [r[0], r[1], r[2], r[4]])
        .collect()
}

fn name(guard: Guard) -> String {
    match guard {
        Guard::Auth => "auth".into(),
        Guard::Owner => "owner".into(),
        Guard::Coach => "coach".into(),
        Guard::ApiToken => "api-token".into(),
        Guard::AdminToken => "admin-token".into(),
        Guard::Feature(key) => format!("feature:{key}"),
        Guard::Limit(_) => "ratelimit".into(),
    }
}

fn settings(base_url: bool, mail: bool, oidc: bool) -> Settings {
    Settings {
        base_url,
        mail,
        oidc,
        admin_token: format!(" {TOKEN} "),
        owner_email: "owner@example.com".into(),
        ..Settings::default()
    }
}

fn app(settings: Settings) -> (TempDir, Shared) {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("a.db"), &Options::new(dir.path())).unwrap();
    let limiter = |max| Limiter::new(max, Duration::from_secs(60));
    let limits = Limiters {
        register: limiter(5),
        search: limiter(60),
        admin: limiter(30),
        oidc: limiter(20),
    };
    let app = App {
        db,
        settings,
        limits,
    };
    (dir, Arc::new(app))
}

fn user(app: &App, email: &'static str, coach: bool) -> CurrentUser {
    let user = app.db.write_blocking(|tx| {
        let id = users::create(tx, email, "", "Ada")?;
        users::set_coach(tx, id, coach)?;
        users::get(tx, id)
    });
    CurrentUser(Arc::new(user.unwrap()))
}

fn from(ip: [u8; 4], method: &str, path: &str) -> Request {
    let req = Request::builder().method(method).uri(path);
    let mut req = req.body(Body::empty()).unwrap();
    let ip = ip.into();
    req.extensions_mut().insert(Client { ip, https: false });
    req
}

fn request(method: &str, path: &str) -> Request {
    from([192, 0, 2, 1], method, path)
}

/// Status, `Location` and body.
async fn send(app: &Shared, req: Request) -> (u16, String, String) {
    let res = router(app).oneshot(req).await.unwrap();
    let location = res.headers().get("location");
    let location = location.map_or("", |v| v.to_str().unwrap()).to_owned();
    let status = res.status().as_u16();
    let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, location, String::from_utf8(body.to_vec()).unwrap())
}

/// The routes of each configuration are those of Go, with the same guards, and `/readyz`.
#[test]
fn the_table_is_the_contract() {
    for (settings, count) in [
        (settings(false, false, false), 220),
        (settings(true, false, false), 226),
        (settings(true, true, false), 231),
        (settings(true, false, true), 230),
        (settings(true, true, true), 235),
    ] {
        let on = |needs: &str| {
            needs.split(',').all(|n| match n {
                "-" => true,
                "NUTREEK_BASE_URL" => settings.base_url,
                "NUTREEK_SMTP_HOST" => settings.mail,
                "NUTREEK_OIDC_ISSUER" => settings.oidc,
                n => panic!("{n}"),
            })
        };
        // Not in the table: CSRF is on every request that is not a read, and the caps of the demo
        // are in its own build.
        let elsewhere = ["-", "csrf", "demo-cap"];
        let want: BTreeSet<_> = contract()
            .into_iter()
            .filter(|r| on(r[3]))
            .map(|[method, path, guards, _]| {
                let guards = guards.split(',').filter(|g| !elsewhere.contains(g));
                (method, path, guards.map(str::to_owned).collect())
            })
            .collect();
        let routes = ROUTES.iter().filter(|r| r.3.met(&settings));
        let got: Vec<(_, _, Vec<_>)> = routes
            .filter(|r| r.1 != "/readyz")
            .map(|r| (r.0, r.1, r.2.iter().map(|g| name(*g)).collect()))
            .collect();
        assert_eq!(got.len(), count);
        assert_eq!(got.into_iter().collect::<BTreeSet<_>>(), want);
    }
}

/// Asks every route as a stranger: each guard of the contract refuses, and nothing that changes
/// something is without one.
#[tokio::test]
async fn a_stranger_reaches_nothing() {
    let (_dir, app) = app(settings(true, true, true));
    let mut refused = 0;
    for [method, pattern, guards, _] in contract() {
        let path = match pattern.split_once("{section") {
            Some((before, _)) => format!("{before}app"),
            None => pattern.replace('*', "js/none.js").replace(['{', '}'], ""),
        };
        let has = |guard| guards.split(',').any(|g| g == guard);
        let method = if method == "*" { "POST" } else { method };
        let (status, location, body) = send(&app, request(method, &path)).await;
        let want = if has("csrf") {
            (403, "", "CSRF verification failed")
        } else if has("admin-token") {
            (403, "", "invalid admin token")
        } else if has("api-token") {
            (401, "", r#"{"error":"missing token"}"#)
        } else if has("auth") {
            (303, "/login", "")
        } else {
            assert_eq!(method, "GET", "{path} changes something without a guard");
            continue;
        };
        assert_eq!(
            (status, &*location, body.trim_end()),
            want,
            "{method} {path}"
        );
        refused += 1;
    }
    assert_eq!(refused, 235 - 13);

    // An address that does not exist says no more.
    for (method, path, want) in [
        ("GET", "/api/v1/none", 401),
        ("GET", "/api/v1/water", 401),
        ("POST", "/none", 403),
        ("GET", "/none", 404),
        ("GET", "/static/js", 404),
    ] {
        let (status, _, _) = send(&app, request(method, path)).await;
        assert_eq!(status, want, "{method} {path}");
    }
}

/// The guards look at the user the request carries, which the sign-in of P10 will set. 501 is a
/// handler that is not built yet, behind them.
#[tokio::test]
async fn who_may_go_where() {
    let (_dir, app) = app(settings(false, false, false));
    let ada = user(&app, "ada@example.com", false);
    let coach = user(&app, "coach@example.com", true);
    let owner = user(&app, "Owner@example.com", false);
    for (who, method, path, want) in [
        (&ada, "GET", "/recipes/7", 501),
        (&ada, "GET", "/coach", 404),
        (&coach, "GET", "/coach", 501),
        (&ada, "GET", "/admin/panel", 404),
        (&coach, "GET", "/admin/panel", 404),
        (&owner, "GET", "/admin/panel", 501),
        // To be signed in does not replace the CSRF token.
        (&owner, "POST", "/ingredients", 403),
        // The word of a route beside a parameter is no id.
        (&ada, "GET", "/recipes/import", 404),
    ] {
        let mut req = request(method, path);
        req.extensions_mut().insert(who.clone());
        assert_eq!(send(&app, req).await.0, want, "{method} {path}");
    }
}

#[tokio::test]
async fn admin_token_and_limit() {
    let mut settings = settings(false, false, false);
    let (_dir, app) = app(settings.clone());
    let ask = |ip, token: &str| {
        let mut req = from(ip, "GET", "/admin/off-status");
        let token = token.parse().unwrap();
        req.headers_mut().insert("x-admin-token", token);
        req
    };
    let ip = [192, 0, 2, 1];
    assert_eq!(send(&app, ask(ip, TOKEN)).await.0, 501, "not built yet");
    for wrong in ["", "a made-up admin toke", "a made-up admin token2"] {
        assert_eq!(send(&app, ask(ip, wrong)).await.0, 403, "{wrong:?}");
    }
    // The limit counts before the token is looked at: 30 in a minute.
    for _ in 4..30 {
        send(&app, ask(ip, "wrong")).await;
    }
    let mut late = ask(ip, TOKEN);
    let italian = "it".parse().unwrap();
    late.headers_mut().insert("accept-language", italian);
    let (status, _, body) = send(&app, late).await;
    let message = t(Lang::It, "auth.error.too_many_requests");
    assert_eq!((status, body.trim_end()), (429, &*message));
    assert_eq!(send(&app, ask([192, 0, 2, 2], TOKEN)).await.0, 501);

    settings.admin_token = " ".into();
    let (_dir, off) = super::tests::app(settings);
    assert_eq!(send(&off, ask(ip, "")).await.0, 404, "off without a token");
}

#[tokio::test]
async fn premium_features() {
    let mut settings = settings(false, false, false);
    let (_free, free) = app(settings.clone());
    assert!(has_feature(&free, None, "auto_plan").await);
    settings.premium = true;
    let (_dir, app) = app(settings);
    let CurrentUser(ada) = user(&app, "ada@example.com", false);
    let CurrentUser(owner) = user(&app, "owner@example.com", false);

    let set = |on: bool, premium: bool| {
        let done = app.db.write_blocking(|tx| {
            instance::set_feature_enabled(tx, "auto_plan", on)?;
            instance::set_feature_premium(tx, "auto_plan", premium)
        });
        done.unwrap();
    };
    for (on, premium, want) in [
        (true, false, true),
        (false, false, false),
        (true, true, false),
    ] {
        set(on, premium);
        let got = has_feature(&app, Some(&ada), "auto_plan").await;
        assert_eq!(got, want, "on {on}, premium {premium}");
    }
    assert!(!has_feature(&app, None, "auto_plan").await);
    let paid = app.db.write_blocking(|tx| {
        let sql = "INSERT INTO subscriptions (user_id, status) VALUES (?, 'active')";
        Ok(tx.execute(sql, [ada.id])?)
    });
    paid.unwrap();
    assert!(has_feature(&app, Some(&ada), "auto_plan").await);

    // The database does not answer: closed (OQ-19), but not for the owner.
    let broken = app
        .db
        .write_blocking(|tx| Ok(tx.execute_batch("DROP TABLE features")?));
    broken.unwrap();
    assert!(!has_feature(&app, Some(&ada), "auto_plan").await);
    assert!(has_feature(&app, Some(&owner), "auto_plan").await);

    let page = "/upgrade?da=auto_plan";
    for (name, value, status, header, want) in [
        ("hx-request", "true", 403, "hx-redirect", page),
        ("accept", "text/html,*/*", 303, "location", page),
        ("accept", "*/*", 403, "content-type", "application/json"),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(name, HeaderValue::from_static(value));
        let res = no_feature("auto_plan", &headers);
        assert_eq!(
            (res.status().as_u16(), &res.headers()[header]),
            (status, &HeaderValue::from_static(want))
        );
    }
}
