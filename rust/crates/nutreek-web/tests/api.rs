//! `/api/v1` and the health routes on a real database, and the end of the server while clients
//! write (S15).

use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use nutreek_domain::date::{monday_of, parse_day};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::{Macros, Unit};
use nutreek_store::{Db, Options, api_tokens, ingredients, users, water, weeks};
use nutreek_web::{Limits, Proxies, Settings, serve};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tower::ServiceExt as _;

struct Site {
    dir: TempDir,
    db: Db,
    app: Router,
    user: UserId,
    token: String,
}

fn open(dir: &TempDir) -> Db {
    let options = Options::new(dir.path());
    Db::open(&dir.path().join("a.db"), &options).unwrap()
}

fn site(settings: Settings) -> Site {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir);
    let made = db.write_blocking(|tx| {
        let user = users::create(tx, "ada@example.com", "", "Ada <b>")?;
        Ok((user, api_tokens::create(tx, user, "test", [7; 32])?))
    });
    let (user, token) = made.unwrap();
    let app = nutreek_web::router(db.clone(), settings);
    Site {
        dir,
        db,
        app,
        user,
        token,
    }
}

impl Site {
    /// Status and JSON; the body is `null` when it is not JSON.
    async fn send(&self, method: &str, path: &str, token: &str, body: &str) -> (u16, Value) {
        let req = Request::builder().method(method).uri(path);
        let req = req.header("authorization", format!("Bearer {token}"));
        let req = req.body(Body::from(body.to_owned())).unwrap();
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status().as_u16();
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        self.send("GET", path, &self.token, "").await
    }

    async fn post(&self, path: &str, body: &str) -> (u16, Value) {
        self.send("POST", path, &self.token, body).await
    }
}

#[tokio::test]
async fn reads() {
    let site = site(Settings::default());
    let (user, monday) = (site.user, parse_day("2026-12-21").unwrap());
    let me = json!({
        "id": user.get(), "email": "ada@example.com", "display_name": "Ada <b>", "role": "user",
    });
    assert_eq!(site.get("/api/v1/me").await, (200, me));
    let error = json!({ "error": "invalid token" });
    let wrong = site.send("GET", "/api/v1/me", "nutreek_none", "").await;
    assert_eq!(wrong, (401, error));
    let used = site.db.read_blocking(|c| api_tokens::list(c, user));
    assert!(used.unwrap()[0].last_used_at.is_some());

    let food = site.db.write_blocking(|tx| {
        let values = ingredients::Values {
            name: "Oats",
            brand: Some("Example"),
            unit: Unit::Gram,
            per_100: Macros {
                kcal: 372.5,
                protein: 13.0,
                carbs: 59.0,
                fat: 7.0,
            },
            unit_weight_g: None,
            default_quantity: None,
            micros: Default::default(),
        };
        let food = ingredients::create_local(tx, user, &values)?;
        let week = weeks::open(tx, user, monday)?;
        let meal = weeks::add_meal(tx, user, week.id, 2, "Lunch", "", "")?;
        let food = nutreek_store::FoodId::Ingredient(food);
        weeks::add_item(tx, user, meal, food, 33.0, "g")
    });
    food.unwrap();
    let (status, found) = site.get("/api/v1/ingredients?q=oats&limit=500").await;
    assert_eq!(status, 200);
    let mut oats = found[0].clone();
    oats["id"] = 0.into();
    let want = json!({
        "id": 0, "name": "Oats", "brand": "Example", "unit": "g",
        "kcal_per_100": 372.5, "protein_per_100": 13, "carbs_per_100": 59, "fat_per_100": 7,
    });
    assert_eq!((found.as_array().unwrap().len(), oats), (1, want));
    assert_eq!(
        site.get("/api/v1/ingredients?q=none").await,
        (200, json!([]))
    );

    let (status, week) = site.get("/api/v1/week?start=2026-12-24").await;
    assert_eq!((status, &week["week_start"]), (200, &json!("2026-12-21")));
    let day = json!({
        "date": "2026-12-23", "kcal": 122.93, "protein_g": 4.29, "carbs_g": 19.47, "fat_g": 2.31,
    });
    assert_eq!(week["days"][2], day);
    let empty = json!({
        "date": "2026-12-27", "kcal": 0, "protein_g": 0, "carbs_g": 0, "fat_g": 0,
    });
    assert_eq!(week["days"][6], empty);
    let today = jiff::ZonedDateTime::now().date();
    let (_, week) = site.get("/api/v1/week").await;
    assert_eq!(week["week_start"], monday_of(today).to_string());
    let error = json!({ "error": "invalid start parameter (format YYYY-MM-DD)" });
    assert_eq!(
        site.get("/api/v1/week?start=24-12-2026").await,
        (400, error)
    );
}

#[tokio::test]
async fn writes() {
    let site = site(Settings::default());
    let day = parse_day("2026-12-24").unwrap();
    let done = json!({ "ok": "true" });
    // As Go's decoder: another case, unknown fields and what follows the object do not matter.
    for body in [
        r#"{"date":"2026-12-24","amount_ml":250}"#,
        r#"{"Date":"2026-12-24","AMOUNT_ML":250,"more":[1]} and more"#,
    ] {
        assert_eq!(site.post("/api/v1/water", body).await, (201, done.clone()));
    }
    let total = site.db.read_blocking(|c| water::total(c, site.user, day));
    assert_eq!(total.unwrap(), 500);
    let body = r#"{"date":"2026-12-24","weight_kg":70.5}"#;
    let (status, id) = site.post("/api/v1/weight", body).await;
    assert!(status == 201 && id["id"].is_i64(), "{status} {id}");
    let body = r#"{"date":"2026-12-24","activity_id":1,"duration_minutes":30}"#;
    let (status, id) = site.post("/api/v1/workout", body).await;
    assert!(status == 201 && id["id"].is_i64(), "{status} {id}");

    let date = "invalid date field (format YYYY-MM-DD)";
    for (path, body, why) in [
        ("water", "", "invalid JSON"),
        ("water", "[]", "invalid JSON"),
        ("water", r#"{"date":1}"#, "invalid JSON"),
        ("water", r#"{"date":"x","amount_ml":1.5}"#, "invalid JSON"),
        ("water", "null", date),
        ("water", r#"{"date":"24/12/2026","amount_ml":1}"#, date),
        (
            "water",
            r#"{"date":"2026-12-24","amount_ml":null}"#,
            "amount_ml must be positive",
        ),
        (
            "weight",
            r#"{"date":"2026-12-24","weight_kg":501}"#,
            "invalid weight_kg",
        ),
        // DV-63: the limits of the tables.
        (
            "weight",
            r#"{"date":"2026-12-24","weight_kg":500}"#,
            "invalid weight_kg",
        ),
        (
            "workout",
            r#"{"date":"2026-12-24","activity_id":1,"duration_minutes":721}"#,
            "duration_minutes must be at most 720",
        ),
        ("weight", r#"{"date":"2026-12-24"}"#, "invalid weight_kg"),
        (
            "workout",
            r#"{"date":"2026-12-24"}"#,
            "activity_id is required",
        ),
        (
            "workout",
            r#"{"date":"2026-12-24","activity_id":1}"#,
            "duration_minutes must be positive",
        ),
        (
            "workout",
            r#"{"date":"2026-12-24","activity_id":999999,"duration_minutes":1}"#,
            "unknown activity_id",
        ),
    ] {
        let got = site.post(&format!("/api/v1/{path}"), body).await;
        assert_eq!(got, (400, json!({ "error": why })), "{path} {body}");
    }
}

/// DV-01: the token is enough, and nothing else is.
#[tokio::test]
async fn a_cookie_is_not_a_token() {
    let site = site(Settings::default());
    for (name, value, want) in [
        ("cookie", "nutreek_session=a; csrf_token=b", 403),
        ("authorization", "Basic YTpi", 403),
        ("authorization", "Bearer ", 403),
        ("authorization", "Bearer x", 401),
    ] {
        let req = Request::builder().method("POST").uri("/api/v1/water");
        let req = req.header(name, value).body(Body::empty()).unwrap();
        let res = site.app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), want, "{name}: {value}");
    }
}

#[tokio::test]
async fn a_premium_api() {
    let site = site(Settings {
        premium: true,
        ..Settings::default()
    });
    let set = site
        .db
        .write_blocking(|tx| nutreek_store::instance::set_feature_premium(tx, "api_access", true));
    set.unwrap();
    let error = json!({ "error": "feature not available on your plan" });
    assert_eq!(site.get("/api/v1/me").await, (403, error));
}

/// DV-42: a write that waits too long is told to come back.
#[tokio::test]
async fn too_many_writes() {
    let site = site(Settings::default());
    let db = site.db.clone();
    let (held, holds) = oneshot::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let hold = tokio::task::spawn_blocking(move || {
        db.write_blocking(|_| {
            held.send(()).unwrap();
            // Until the answer is there; an error is a test that failed before.
            let _ = released.recv();
            Ok(())
        })
    });
    holds.await.unwrap();
    let req = Request::builder().method("POST").uri("/api/v1/water");
    let req = req.header("authorization", format!("Bearer {}", site.token));
    let body = r#"{"date":"2026-12-24","amount_ml":1}"#;
    let res = site
        .app
        .clone()
        .oneshot(req.body(Body::from(body)).unwrap());
    let res = res.await.unwrap();
    assert_eq!(res.status(), 503);
    assert_eq!(res.headers()["retry-after"], "5");
    // Reads go on.
    assert_eq!(health(&site.app, "/readyz").await, (200, "ok".into()));
    release.send(()).unwrap();
    hold.await.unwrap().unwrap();
}

/// DV-44 is the only cap: bodies above the 2 MiB of axum are read.
#[tokio::test]
async fn a_big_body() {
    let site = site(Settings::default());
    let body = |size| {
        let more = "a".repeat(size);
        format!(r#"{{"date":"2026-12-24","amount_ml":1,"more":"{more}"}}"#)
    };
    assert_eq!(site.post("/api/v1/water", &body(3 << 20)).await.0, 201);
    // Without a declared length: cut off while it is read.
    assert_eq!(site.post("/api/v1/water", &body(11 << 20)).await.0, 400);
}

async fn health(app: &Router, path: &str) -> (u16, String) {
    let req = Request::builder().uri(path).body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, String::from_utf8(body.to_vec()).unwrap())
}

#[tokio::test]
async fn healthy_or_not() {
    let site = site(Settings::default());
    for path in ["/healthz", "/readyz"] {
        assert_eq!(health(&site.app, path).await, (200, "ok".into()));
    }
    let broken = site
        .db
        .write_blocking(|tx| Ok(tx.execute_batch("DROP TABLE instance_settings")?));
    broken.unwrap();
    for path in ["/healthz", "/readyz"] {
        assert_eq!(health(&site.app, path).await, (503, "db down\n".into()));
    }
}

/// S15: every write that was answered with 201 is in the file after the server stopped, and the
/// server stops in time.
#[tokio::test(flavor = "multi_thread")]
async fn no_answered_write_is_lost_at_the_end() {
    let site = site(Settings::default());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let app = site.app.clone();
    let server = tokio::spawn(async move {
        let stopped = async { drop(stopped.await) };
        serve(
            listener,
            app,
            &Proxies::default(),
            Limits::default(),
            stopped,
        )
        .await
    });
    let clients: Vec<_> = (0..8)
        .map(|_| {
            let body = r#"{"date":"2026-12-24","amount_ml":1}"#;
            let request = format!(
                "POST /api/v1/water HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\n\
                 Content-Length: {}\r\n\r\n{body}",
                site.token,
                body.len()
            );
            tokio::spawn(async move {
                let mut saved = 0;
                let Ok(mut tcp) = TcpStream::connect(addr).await else {
                    return saved;
                };
                let mut buf = vec![0; 4096];
                while tcp.write_all(request.as_bytes()).await.is_ok() {
                    match tcp.read(&mut buf).await {
                        Ok(n) if buf[..n].starts_with(b"HTTP/1.1 201") => saved += 1,
                        _ => break,
                    }
                }
                saved
            })
        })
        .collect();
    tokio::time::sleep(Duration::from_millis(500)).await;
    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
    let mut saved = 0;
    for client in clients {
        saved += client.await.unwrap();
    }
    assert!(saved > 8, "only {saved} writes: no load");

    let Site {
        dir, db, app, user, ..
    } = site;
    drop((db, app));
    let day = parse_day("2026-12-24").unwrap();
    let total = open(&dir).read_blocking(|c| water::total(c, user, day));
    // One that was saved may have lost its answer; the other way round is the fault.
    let total = total.unwrap();
    assert!(
        (saved..=saved + 8).contains(&total),
        "{saved} answers, {total} rows"
    );
}
