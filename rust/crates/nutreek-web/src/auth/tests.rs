//! A browser that keeps its cookies, against the router with its layers. The passwords are made up.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody, to_bytes};
use axum::extract::{DefaultBodyLimit, Request};
use hyper::body::Frame;
use nutreek_domain::id::UserId;
use nutreek_store::{Db, Options, Write};
use tempfile::TempDir;
use tokio::time::timeout;
use tower::ServiceExt as _;

use super::*;
use crate::Settings;
use crate::escape::url_query;

mod account;
mod household;
mod ingredients;
mod nutrition_plan;
mod passkeys;
mod profile;
mod recipes;
mod recovery;
mod second_step;
mod security;
mod settings;
mod shopping;
mod sso;
mod stats;
mod templates;
mod week;

const PASSWORD: &str = "a made-up password";
const KEY: [u8; 32] = [3; 32];

fn open(dir: &TempDir, settings: Settings) -> Arc<App> {
    let mut options = Options::new(dir.path());
    options.secret = settings.secret.clone();
    let db = Db::open(&dir.path().join("a.db"), &options).unwrap();
    let session_key = Some(KEY.to_vec());
    Arc::new(App::new(
        db,
        Settings {
            session_key,
            ..settings
        },
    ))
}

/// With the account of Ada.
fn site(settings: Settings) -> (TempDir, Arc<App>, UserId) {
    let dir = tempfile::tempdir().unwrap();
    let app = open(&dir, settings);
    let hash = password::hash(PASSWORD, [1; 16]);
    let ada = write(&app, |tx| {
        users::create(tx, "ada@example.com", &hash, "Ada")
    });
    (dir, app, ada)
}

fn write<T>(app: &App, f: impl FnOnce(&Write<'_>) -> nutreek_store::Result<T>) -> T {
    app.db.write_blocking(f).unwrap()
}

struct Page {
    status: u16,
    location: String,
    retry_after: String,
    cache: Vec<String>,
    set: Vec<String>,
    body: String,
}

impl Page {
    /// The text of the red box, empty when there is none.
    fn error(&self) -> &str {
        let at = self.body.split_once("text-danger px-4 py-2.5\">");
        at.map_or("", |(_, rest)| rest.split('<').next().unwrap())
    }

    fn token(&self) -> &str {
        let (_, rest) = self
            .body
            .split_once("name=\"csrf_token\" value=\"")
            .unwrap();
        rest.split('"').next().unwrap()
    }

    fn sets(&self, cookie: &str) -> Option<&String> {
        self.set.iter().find(|c| c.starts_with(cookie))
    }
}

struct Browser<'a> {
    app: &'a Arc<App>,
    cookies: BTreeMap<String, String>,
    /// Every request comes from another address: the limit of each is not what is tested.
    ip: [u8; 4],
    /// A header that every request has besides.
    extra: Option<(&'static str, String)>,
}

impl<'a> Browser<'a> {
    fn new(app: &'a Arc<App>) -> Self {
        let cookies = BTreeMap::from([("lang".to_owned(), "en".to_owned())]);
        let ip = [198, 51, 100, 0];
        let extra = None;
        Self {
            app,
            cookies,
            ip,
            extra,
        }
    }

    async fn send(&mut self, method: &str, path: &str, form: &str) -> Page {
        let kind = ("content-type", "application/x-www-form-urlencoded");
        self.send_with(method, path, kind, form).await
    }

    async fn send_with(
        &mut self,
        method: &str,
        path: &str,
        header: (&str, &str),
        body: &str,
    ) -> Page {
        self.ip[3] += 1;
        let cookies: Vec<_> = self
            .cookies
            .iter()
            .map(|(n, v)| format!("{n}={v}"))
            .collect();
        let mut req = Request::builder();
        if let Some((name, value)) = &self.extra {
            req = req.header(*name, value);
        }
        let mut req = req
            .method(method)
            .uri(path)
            .header("host", "a.example")
            .header("origin", "http://a.example")
            .header(header.0, header.1)
            .header("cookie", cookies.join("; "))
            .body(Body::from(body.to_owned()))
            .unwrap();
        let (ip, https) = (self.ip.into(), false);
        req.extensions_mut().insert(Client { ip, https });
        // As in `layers::wrap`: the check of the token knows the limits.
        let site = crate::routes::router(self.app).layer(DefaultBodyLimit::disable());
        let res = site.oneshot(req).await.unwrap();
        let text = |v: &HeaderValue| v.to_str().unwrap().to_owned();
        let page = Page {
            status: res.status().as_u16(),
            location: res.headers().get("location").map_or_else(String::new, text),
            retry_after: res
                .headers()
                .get("retry-after")
                .map_or_else(String::new, text),
            cache: res
                .headers()
                .get_all("cache-control")
                .iter()
                .map(text)
                .collect(),
            set: res
                .headers()
                .get_all("set-cookie")
                .iter()
                .map(text)
                .collect(),
            body: {
                let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
                String::from_utf8(body.to_vec()).unwrap()
            },
        };
        for cookie in &page.set {
            let (name, value) = cookie.split(';').next().unwrap().split_once('=').unwrap();
            if value.is_empty() {
                self.cookies.remove(name);
            } else {
                self.cookies.insert(name.to_owned(), value.to_owned());
            }
        }
        page
    }

    async fn get(&mut self, path: &str) -> Page {
        self.send("GET", path, "").await
    }

    /// Posts with the token of the sign-in page, as its form does.
    async fn post(&mut self, path: &str, fields: &[(&str, &str)]) -> Page {
        let token = self.form_token().await;
        let token = [("csrf_token", &*token)];
        let fields = token.iter().chain(fields);
        let fields: Vec<_> = fields
            .map(|(n, v)| format!("{n}={}", url_query(v)))
            .collect();
        self.send("POST", path, &fields.join("&")).await
    }

    async fn form_token(&mut self) -> String {
        // This one has a form for whoever asks.
        let mut stranger = Browser::new(self.app);
        if let Some(known) = self.cookies.get("csrf_token") {
            stranger.cookies.insert("csrf_token".into(), known.clone());
        }
        let form = stranger.get("/login").await;
        self.cookies.insert(
            "csrf_token".into(),
            stranger.cookies["csrf_token"].to_owned(),
        );
        form.token().to_owned()
    }

    async fn login(&mut self, email: &str, password: &str) -> Page {
        let fields = [("email", email), ("password", password)];
        self.post("/login", &fields).await
    }

    /// Who is signed in gets the week at `/`, and nobody the home page.
    async fn is_in(&mut self) -> bool {
        let page = self.get("/").await;
        assert_eq!(page.status, 200);
        page.body.contains("id=\"day-panel\"")
    }
}

/// Ada sends a form that waits for the database while her session ends: it leads to the sign-in.
async fn ends_meanwhile(app: &Arc<App>, path: &str, form: &[(&str, &str)]) {
    let mut browser = account::signed_in(app).await;
    let db = app.db.clone();
    let (held, holding) = tokio::sync::oneshot::channel();
    let meanwhile = tokio::spawn(async move {
        db.write(move |tx| {
            let _ = held.send(()); // the writer is taken: the request can only wait for it
            std::thread::sleep(Duration::from_millis(500));
            Ok(tx.execute("DELETE FROM user_sessions", []).map(drop)?)
        })
        .await
    });
    holding.await.unwrap();
    let page = browser.post(path, form).await;
    meanwhile.await.unwrap().unwrap();
    assert_eq!((page.status, &*page.location), (303, "/login"), "{path}");
}

fn error(name: &str) -> String {
    i18n::t(Lang::En, &format!("auth.error.{name}")).replace('\'', "&#39;")
}

#[tokio::test]
async fn signing_in_and_out() {
    let (_dir, app, _) = site(Settings {
        prod: true,
        ..Settings::default()
    });
    let mut phone = Browser::new(&app);
    let home = phone.get("/").await;
    assert_eq!(home.status, 200);
    assert!(
        home.sets("nutreek_session").is_none(),
        "nothing to remember yet"
    );
    let csrf = home.sets("csrf_token").unwrap();
    assert!(csrf.ends_with("; Path=/; Max-Age=43200; HttpOnly; Secure; SameSite=Lax"));

    let done = phone.login(" ADA@example.com ", PASSWORD).await;
    assert_eq!((done.status, &*done.location), (303, "/"));
    let cookie = done.sets("nutreek_session").unwrap();
    assert!(cookie.ends_with("; Path=/; Max-Age=604800; HttpOnly; Secure; SameSite=Lax"));
    let device = done.sets("nutreek_device").unwrap();
    assert!(device.ends_with("; Path=/; Max-Age=31536000; HttpOnly; Secure; SameSite=Lax"));
    assert!(
        done.sets("csrf_token").is_none(),
        "the token of the forms stays"
    );
    assert!(phone.is_in().await);
    for path in ["/login", "/register"] {
        let away = phone.get(path).await;
        assert_eq!((away.status, &*away.location), (303, "/"), "{path}");
    }

    // Another device has a session of its own, and signing out ends one of them.
    let mut desk = Browser::new(&app);
    desk.login("ada@example.com", PASSWORD).await;
    assert_ne!(
        desk.cookies["nutreek_session"],
        phone.cookies["nutreek_session"]
    );
    let stolen = phone.cookies["nutreek_session"].clone();
    let out = phone.post("/logout", &[]).await;
    assert_eq!((out.status, &*out.location), (303, "/login"));
    assert!(out.sets("nutreek_session=;").unwrap().contains("Max-Age=0"));
    assert!(out.sets("nutreek_device").is_none(), "it stays known");
    phone.cookies.insert("nutreek_session".into(), stolen);
    assert!(!phone.is_in().await && desk.is_in().await);
}

/// Go draws the layout of who is signed in around the errors of these forms; not built yet.
#[tokio::test]
async fn an_error_when_signed_in_has_no_signed_out_page() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = Browser::new(&app);
    browser.login("ada@example.com", PASSWORD).await;
    for path in ["/login", "/register"] {
        let page = browser.post(path, &[]).await;
        assert_eq!((page.status, &*page.body), (501, "not built yet\n"));
    }
    // The limit of the address too.
    for i in 0..6 {
        browser.ip = [192, 0, 2, 0];
        let page = browser.login("ada@example.com", "wrong").await;
        assert_eq!((page.status, &*page.body), (501, "not built yet\n"), "{i}");
    }
    assert!(browser.is_in().await);
}

/// The page knows the address as it was typed: with a slash it is neither of the two, as in Go.
#[tokio::test]
async fn a_slash_at_the_end_shows_in_the_page() {
    let (_dir, app, _) = site(Settings::default());
    let site = crate::wrap(crate::routes::router(&app), &crate::Proxies::default());
    for (path, links) in [
        ("/login", 1),
        ("/login/", 2),
        ("/register", 1),
        ("/register/", 2),
    ] {
        let req = Request::get(path).body(Body::empty()).unwrap();
        let res = site.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), 200, "{path}");
        let body = to_bytes(res.into_body(), usize::MAX).await.unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        let next = format!("name=\"next\" value=\"{path}\"");
        assert!(body.contains(&next), "{path}");
        let header = [
            "href=\"/login\" class=\"btn",
            "href=\"/register\" class=\"btn",
        ];
        let shown = header.iter().filter(|link| body.contains(**link)).count();
        assert_eq!(shown, links, "{path}");
    }
}

/// A cookie put in the browser of somebody else before the sign-in must not be worth theirs.
#[tokio::test]
async fn a_sign_in_changes_the_session() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = Browser::new(&app);
    browser.login("ada@example.com", PASSWORD).await;
    let before = browser.cookies["nutreek_session"].clone();
    let form = [
        ("email", "eve@example.com"),
        ("display_name", "Eve"),
        ("password", PASSWORD),
    ];
    assert_eq!(
        browser.post("/register", &form).await.location,
        "/onboarding"
    );
    assert_ne!(browser.cookies["nutreek_session"], before);
    let mut other = Browser::new(&app);
    other.cookies.insert("nutreek_session".into(), before);
    assert!(browser.is_in().await && !other.is_in().await);

    // Made-up cookies, and one of the Go app with its row there.
    let go = "Zm9yIHRoZSB0ZXN0cywgb25lIG9mIHRoZSBHbyBhcHA";
    write(&app, |tx| {
        let sql = "INSERT INTO sessions (token, data, expiry) VALUES (?, x'00', 9e9)";
        Ok(tx.execute(sql, [go])?)
    });
    for cookie in [go, "x", "a.b"] {
        other
            .cookies
            .insert("nutreek_session".into(), cookie.into());
        assert_eq!(other.get("/login").await.status, 200, "{cookie}");
        assert!(!other.is_in().await, "{cookie}");
    }

    // An account that is deleted, or has another password, is out on every device.
    let mut device = Browser::new(&app);
    device.login("ada@example.com", PASSWORD).await;
    write(&app, |tx| users::set_password(tx, ada, "$2a$12$another"));
    assert!(!device.is_in().await);
    // As Go deletes one: it knows nothing of the sessions here.
    assert!(browser.is_in().await);
    write(&app, |tx| {
        Ok(tx.execute("DELETE FROM users WHERE email = 'eve@example.com'", [])?)
    });
    assert!(!browser.is_in().await);
    let rows = "SELECT count(*) FROM user_sessions";
    let left = write(&app, |tx| {
        Ok(tx.query_row(rows, [], |r| r.get::<_, i64>(0))?)
    });
    assert_eq!(left, 0);
}

#[tokio::test]
async fn the_use_of_a_session_is_written_down_now_and_then() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = Browser::new(&app);
    browser.login("ada@example.com", PASSWORD).await;
    let cookie = browser.cookies["nutreek_session"].clone();
    assert!(browser.get("/none").await.sets("nutreek_session").is_none());
    write(&app, |tx| {
        Ok(tx.execute("UPDATE user_sessions SET expires_at = expires_at - 300", [])?)
    });
    let asset = browser.get("/static/js/theme.js").await;
    assert!(asset.sets("nutreek_session").is_none(), "files are no use");
    let page = browser.get("/none").await;
    let again = page.sets("nutreek_session").unwrap();
    assert!(again.starts_with(&format!("nutreek_session={cookie}; ")));
    assert!(again.contains("Max-Age=604800"), "{again}");
    assert!(browser.get("/none").await.sets("nutreek_session").is_none());
}

/// Nothing in the answer says whether somebody has the email, and it costs the same work.
#[tokio::test]
async fn a_wrong_sign_in() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = Browser::new(&app);
    for (email, password) in [
        ("ada@example.com", "wrong"),
        ("nobody@example.com", PASSWORD),
        ("nobody@example.com", ""),
    ] {
        let before = app.passwords.runs.load(Relaxed);
        let page = browser.login(email, password).await;
        assert_eq!(app.passwords.runs.load(Relaxed), before + 1, "{email}");
        assert_eq!(
            (page.status, page.error()),
            (401, &*error("invalid_credentials"))
        );
        assert!(page.body.contains(&format!("value=\"{email}\"")));
        assert!(page.sets("nutreek_session").is_none());
    }
    let page = browser.login("\"><script>", "x").await;
    assert!(!page.body.contains("\"><script>"));
}

/// The time itself, with room for a busy machine: without the work it is a hundredth.
#[tokio::test]
async fn an_unknown_email_takes_as_long() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = Browser::new(&app);
    let mut times = [0.0; 2];
    for (email, time) in ["ada@example.com", "nobody@example.com"]
        .iter()
        .zip(&mut times)
    {
        let start = Instant::now();
        for _ in 0..3 {
            browser.login(email, "wrong").await;
        }
        *time = start.elapsed().as_secs_f64();
    }
    let ratio = times[1] / times[0];
    assert!((0.33..3.0).contains(&ratio), "{times:?}");
}

#[tokio::test]
async fn many_wrong_passwords() {
    let (dir, app, _) = site(Settings::default());
    let mut browser = Browser::new(&app);
    for email in ["ada@example.com", "nobody@example.com"] {
        for _ in 0..10 {
            assert_eq!(browser.login(email, "wrong").await.status, 401);
        }
        let runs = app.passwords.runs.load(Relaxed);
        let page = browser.login(email, PASSWORD).await;
        assert_eq!(
            (page.status, page.error()),
            (429, &*error("too_many_attempts"))
        );
        assert_eq!(app.passwords.runs.load(Relaxed), runs);
    }

    // After a restart too; and when the wait is over the right password is enough.
    drop(app);
    let app = open(&dir, Settings::default());
    let mut browser = Browser::new(&app);
    assert_eq!(browser.login("ada@example.com", PASSWORD).await.status, 429);
    write(&app, |tx| {
        Ok(tx.execute("UPDATE login_failures SET last_at = last_at - 60", [])?)
    });
    assert_eq!(browser.login("ada@example.com", PASSWORD).await.status, 303);
    let count = app
        .db
        .read_blocking(|c| login_failures::count(c, &Counter::email("ada@example.com")));
    assert_eq!(count.unwrap(), 0);
}

/// Ten wrong passwords from a browser that never signed in.
async fn lock(app: &Arc<App>, email: &str) {
    lock_with(app, email, PASSWORD).await;
}

/// `right` is the password of the account by now.
async fn lock_with(app: &Arc<App>, email: &str, right: &str) {
    let mut stranger = Browser::new(app);
    for _ in 0..10 {
        assert_eq!(stranger.login(email, "wrong").await.status, 401);
    }
    assert_eq!(stranger.login(email, right).await.status, 429);
}

/// The count of the email, not of its browsers.
fn wrong(app: &App, email: &str) -> i64 {
    let count = app
        .db
        .read_blocking(|c| login_failures::count(c, &Counter::email(email)));
    count.unwrap()
}

/// DV-13: who knows the email cannot keep its owner out of a browser that signed in before.
#[tokio::test]
async fn a_known_browser_has_its_own_count() {
    let (_dir, app, _) = site(Settings::default());
    let mut phone = Browser::new(&app);
    phone.login("ada@example.com", PASSWORD).await;
    phone.post("/logout", &[]).await;
    lock(&app, "ada@example.com").await;
    let page = phone.login(" ADA@example.com ", PASSWORD).await;
    assert_eq!(page.status, 303);
    assert_eq!(wrong(&app, "ada@example.com"), 10, "it clears its own");
    phone.post("/logout", &[]).await;
    let mut desk = Browser::new(&app);
    assert_eq!(desk.login("ada@example.com", PASSWORD).await.status, 429);

    // It has to wait after as many tries, and it alone.
    write(&app, |tx| {
        login_failures::clear(tx, &Counter::email("ada@example.com"))
    });
    for _ in 0..10 {
        let page = phone.login("ada@example.com", "wrong").await;
        assert_eq!(page.status, 401);
    }
    let runs = app.passwords.runs.load(Relaxed);
    let page = phone.login("ada@example.com", PASSWORD).await;
    assert_eq!(
        (page.status, page.error()),
        (429, &*error("too_many_attempts"))
    );
    assert_eq!(app.passwords.runs.load(Relaxed), runs);
    assert_eq!(wrong(&app, "ada@example.com"), 0);
    assert_eq!(desk.login("ada@example.com", PASSWORD).await.status, 303);
}

#[tokio::test]
async fn another_password_makes_a_browser_unknown() {
    let (_dir, app, ada) = site(Settings::default());
    let mut phone = Browser::new(&app);
    phone.login("ada@example.com", PASSWORD).await;
    lock(&app, "ada@example.com").await;
    assert_eq!(phone.login("ada@example.com", PASSWORD).await.status, 303);
    // The same password with another salt has another stamp.
    let hash = password::hash(PASSWORD, [2; 16]);
    write(&app, |tx| users::set_password(tx, ada, &hash));
    lock(&app, "ada@example.com").await;
    assert_eq!(phone.login("ada@example.com", PASSWORD).await.status, 429);
}

#[tokio::test]
async fn a_cookie_made_up_or_of_another_account_counts_as_none() {
    let (_dir, app, ada) = site(Settings::default());
    // With the same hash: only the email tells the two accounts apart.
    let hash = write(&app, |tx| Ok(users::get(tx, ada)?.password_hash));
    write(&app, |tx| {
        users::create(tx, "bea@example.com", &hash, "Bea")
    });
    let mut tablet = Browser::new(&app);
    tablet.login("bea@example.com", PASSWORD).await;
    let of_bea = tablet.cookies["nutreek_device"].clone();
    let mut forged = of_bea.clone().into_bytes();
    forged[0] = if forged[0] == b'A' { b'E' } else { b'A' };
    let forged = String::from_utf8(forged).unwrap();
    lock(&app, "ada@example.com").await;
    lock(&app, "bea@example.com").await;
    for (i, email, cookie, want) in [
        (1, "ada@example.com", &of_bea, 429),
        (2, "bea@example.com", &forged, 429),
        (3, "nobody@example.com", &of_bea, 401),
        (4, "bea@example.com", &of_bea, 303),
    ] {
        let mut browser = Browser::new(&app);
        browser.ip = [203, 0, 113, i];
        let cookie = cookie.clone();
        browser.cookies.insert("nutreek_device".into(), cookie);
        let page = browser.login(email, PASSWORD).await;
        assert_eq!(page.status, want, "{email}");
    }
    assert_eq!(wrong(&app, "nobody@example.com"), 1);
}

#[tokio::test]
async fn two_accounts_on_one_browser() {
    let (_dir, app, _) = site(Settings::default());
    let mut tablet = Browser::new(&app);
    let bea = [
        ("email", "bea@example.com"),
        ("display_name", "Bea"),
        ("password", PASSWORD),
    ];
    assert_eq!(tablet.post("/register", &bea).await.status, 303);
    let page = tablet.login("ada@example.com", PASSWORD).await;
    assert_eq!(page.status, 303);
    for email in ["ada@example.com", "bea@example.com"] {
        lock(&app, email).await;
        let page = tablet.login(email, PASSWORD).await;
        assert_eq!(page.status, 303, "{email}");
    }
}

#[tokio::test]
async fn five_sign_ins_a_minute_from_an_address() {
    let (_dir, app, _) = site(Settings::default());
    for i in 0..6 {
        let mut browser = Browser::new(&app);
        browser.ip = [192, 0, 2, 0];
        let page = browser.login("ada@example.com", PASSWORD).await;
        assert_eq!(page.status, if i < 5 { 303 } else { 429 });
    }
}

#[tokio::test]
async fn registration() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = Browser::new(&app);
    let (long, name) = ("a".repeat(73), "è".repeat(65));
    for (email, name, password, want) in [
        ("", "Bea", PASSWORD, "fields_required"),
        ("bea@example.com", " ", PASSWORD, "fields_required"),
        ("bea@example.com", "Bea", "", "fields_required"),
        ("Bea <bea@example.com>", "Bea", PASSWORD, "email_invalid"),
        ("bea", &name, "short", "email_invalid"),
        ("bea@example.com", &name, "short", "name_too_long"),
        ("bea@example.com", "Bea", "1234567", "password_short"),
        ("bea@example.com", "Bea", &long, "password_long"),
        ("ADA@example.com", "Bea", PASSWORD, "email_taken"),
    ] {
        let form = [
            ("email", email),
            ("display_name", name),
            ("password", password),
        ];
        let page = browser.post("/register", &form).await;
        assert_eq!((page.status, page.error()), (422, &*error(want)), "{email}");
        assert!(page.sets("nutreek_session").is_none());
        assert!(!page.body.contains(PASSWORD));
    }
    let name = "è".repeat(64);
    let form = [
        ("email", " Bea@Example.com "),
        ("display_name", &*name),
        ("password", PASSWORD),
    ];
    let page = browser.post("/register", &form).await;
    assert_eq!((page.status, &*page.location), (303, "/onboarding"));
    assert!(browser.is_in().await);
    let bea = app
        .db
        .read_blocking(|c| users::by_email(c, "bea@example.com"))
        .unwrap();
    assert_eq!((&*bea.email, bea.display_name), ("bea@example.com", name));
    assert!(bea.password_hash.starts_with("$2a$12$"));

    // An address Go took with a name before it still signs in.
    write(&app, |tx| {
        users::create(tx, "Old <old@example.com>", &bea.password_hash, "Old")
    });
    let page = Browser::new(&app)
        .login("Old <old@example.com>", PASSWORD)
        .await;
    assert_eq!(page.status, 303);
}

#[tokio::test]
async fn closed_registration() {
    let (_dir, app, _) = site(Settings {
        registration_closed: true,
        ..Settings::default()
    });
    let mut browser = Browser::new(&app);
    assert_eq!(browser.get("/register").await.status, 404);
    assert_eq!(browser.post("/register", &[]).await.status, 404);
    for path in ["/", "/login"] {
        let page = browser.get(path).await;
        assert_eq!(page.status, 200);
        assert!(!page.body.contains("/register"), "{path}");
    }
    assert_eq!(browser.login("ada@example.com", PASSWORD).await.status, 303);
}

#[tokio::test]
async fn the_language_of_the_account() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = Browser::new(&app);
    let picked = browser
        .post("/language", &[("lang", "it"), ("next", "/login")])
        .await;
    assert_eq!((picked.status, &*picked.location), (303, "/login"));
    assert!(
        browser
            .get("/login")
            .await
            .body
            .contains("<html lang=\"it\"")
    );
    browser.login("ada@example.com", PASSWORD).await;
    let locale = || {
        app.db
            .read_blocking(|c| users::by_email(c, "ada@example.com"))
    };
    assert_eq!(locale().unwrap().locale, "", "a visitor changes no account");
    browser.post("/language", &[("lang", "en")]).await;
    assert_eq!(locale().unwrap().locale, "en");
    assert_eq!(
        browser.post("/language", &[("lang", "xx")]).await.status,
        400
    );
    browser.post("/language", &[("lang", "")]).await;
    assert_eq!(locale().unwrap().locale, "");
}

#[tokio::test]
async fn a_failure_has_its_page() {
    let (_dir, app, ada) = site(Settings::default());
    write(&app, |tx| users::set_password(tx, ada, "not a hash"));
    let mut browser = Browser::new(&app);
    let page = browser.login("ada@example.com", PASSWORD).await;
    assert_eq!(page.status, 500);
    assert!(
        page.body
            .contains(&i18n::t(Lang::En, "layout.error.server_title"))
    );
    assert!(!page.body.contains("not a hash"));
}

/// A form of many pieces that counts those the server takes. Its length is declared or not.
struct Counted {
    pieces: Vec<Bytes>,
    taken: Arc<AtomicUsize>,
}

impl HttpBody for Counted {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let piece = self.pieces.pop();
        self.taken
            .fetch_add(piece.as_ref().map_or(0, Bytes::len), Relaxed);
        std::task::Poll::Ready(piece.map(|p| Ok(Frame::data(p))))
    }
}

/// Through all the layers: only a file of somebody signed in may be big, nothing around the check
/// makes that limit smaller, and what is refused is not read to its end (DV-44).
#[tokio::test]
async fn how_much_is_read() {
    const PIECE: usize = 64 << 10;
    const SMALL: usize = 1 << 20;
    const BIG: usize = 10 << 20;
    let (_dir, app, _) = site(Settings::default());
    let mut stranger = Browser::new(&app);
    let page = stranger.get("/login").await;
    let token = page.token();
    let mut ada = Browser::new(&app);
    ada.cookies = stranger.cookies.clone();
    ada.login("ada@example.com", PASSWORD).await;
    let mut invented = Browser::new(&app);
    invented.cookies = stranger.cookies.clone();
    invented
        .cookies
        .insert("nutreek_session".into(), "invented.cookie".into());

    let head = "--b\r\nContent-Disposition: form-data; name=\"photo\"; filename=\"a\"\r\n\r\n";
    let field = "\r\n--b\r\nContent-Disposition: form-data; name=\"csrf_token\"\r\n\r\n";
    let routes = crate::wrap(crate::routes::router(&app), &crate::Proxies::default());
    // The most bytes that may be taken: a piece after the limit shows that there is more.
    let (none, small, big) = (0, SMALL + PIECE, BIG + 2 * PIECE);
    for (who, path, photo, token, declared, want, most) in [
        (&ada, "/recipes/7/photo", BIG, token, true, 501, big),
        (&ada, "/recipes/7/photo/", BIG, token, false, 501, big),
        (&ada, "/week/2026-12-21/import", BIG, token, false, 303, big),
        (&ada, "/recipes/7/photo", BIG, "x", false, 403, big),
        (&ada, "/recipes/7/photo", 2 * BIG, token, true, 413, none),
        (&ada, "/recipes/7/photo", 2 * BIG, token, false, 413, big),
        (&ada, "/recipes/7", BIG, token, true, 413, none),
        (&ada, "/recipes/7", BIG, token, false, 413, small),
        (&stranger, "/recipes/7/photo", BIG, token, true, 413, none),
        (&stranger, "/recipes/7/photo", BIG, token, false, 413, small),
        (&invented, "/recipes/7/photo", BIG, token, false, 413, small),
        (&stranger, "/language", 900 << 10, token, true, 303, small),
        (&stranger, "/language", BIG, token, false, 413, small),
        (&stranger, "/login", BIG, token, false, 413, small),
        // Nobody looks whether the token is there.
        (&stranger, "/none", 1000, token, true, 404, none),
        (&stranger, "/none", BIG, token, false, 404, none),
        (&stranger, "/none", BIG, token, true, 413, none),
        (&ada, "/none", BIG, token, false, 404, none),
        (&ada, "/api/v1/none", BIG, token, false, 404, none),
        (&ada, "/recipes/7/photo/none", BIG, token, false, 404, none),
    ] {
        let end = format!("{field}{token}\r\n--b--\r\n");
        let form = Bytes::from([head.as_bytes(), &vec![0xff; photo], end.as_bytes()].concat());
        let cookies = who.cookies.iter().map(|(n, v)| format!("{n}={v}"));
        let mut req = Request::post(path)
            .header("host", "a.example")
            .header("origin", "http://a.example")
            .header("content-type", "multipart/form-data; boundary=b")
            .header("cookie", cookies.collect::<Vec<_>>().join("; "));
        if declared {
            req = req.header("content-length", form.len());
        }
        let pieces = (0..form.len()).step_by(PIECE);
        let pieces = pieces.map(|at| form.slice(at..form.len().min(at + PIECE)));
        let taken = Arc::new(AtomicUsize::new(0));
        let body = Counted {
            pieces: pieces.rev().collect(),
            taken: taken.clone(),
        };
        let req = req.body(Body::new(body)).unwrap();
        let res = routes.clone().oneshot(req).await.unwrap();
        let taken = taken.load(Relaxed);
        let what = format!("{path}, {photo} bytes, declared {declared}");
        assert_eq!(res.status().as_u16(), want, "{what}");
        assert!(taken <= most, "{what}: {taken} taken");
    }

    // The room for a file goes with `POST`, not with the address alone.
    let cookies = ada.cookies.iter().map(|(n, v)| format!("{n}={v}"));
    let req = Request::put("/recipes/7/photo")
        .header("cookie", cookies.collect::<Vec<_>>().join("; "))
        .header("x-csrf-token", token)
        .header("host", "a.example")
        .header("origin", "http://a.example")
        .header("content-length", 2 * SMALL)
        .body(Body::from(vec![0; 2 * SMALL]))
        .unwrap();
    let res = routes.oneshot(req).await.unwrap();
    assert_eq!(res.status().as_u16(), 413, "PUT");
}

/// DV-73: an address that long is nobody's.
#[tokio::test]
async fn an_email_that_is_too_long() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = Browser::new(&app);
    let longest = format!("{}@example.com", "a".repeat(254 - 12));
    let long = format!("a{longest}");
    let form = |email| {
        [
            ("email", email),
            ("display_name", "Bea"),
            ("password", PASSWORD),
        ]
    };
    let page = browser.post("/register", &form(&long)).await;
    assert_eq!((page.status, page.error()), (422, &*error("email_invalid")));
    let page = browser.post("/register", &form(&longest)).await;
    assert_eq!(page.status, 303);

    let rows = || {
        let sql = "SELECT count(*) FROM login_failures";
        write(
            &app,
            |tx| Ok(tx.query_row(sql, [], |r| r.get::<_, i64>(0))?),
        )
    };
    let runs = app.passwords.runs.load(Relaxed);
    let mut visitor = Browser::new(&app);
    for _ in 0..12 {
        let page = visitor.login(&long, PASSWORD).await;
        assert_eq!(
            (page.status, page.error()),
            (401, &*error("invalid_credentials"))
        );
    }
    assert_eq!(app.passwords.runs.load(Relaxed), runs + 12, "as much work");
    assert_eq!(rows(), 0, "nothing to count, and nothing to store");
    assert_eq!(visitor.login(&longest, PASSWORD).await.status, 303);
}

/// Nobody else can check a password until they are dropped.
async fn all_turns(app: &App) -> Vec<crate::passwords::Turn> {
    let mut turns = Vec::new();
    while let Ok(turn) = timeout(Duration::from_millis(50), app.passwords.turn()).await {
        turns.push(turn.unwrap());
    }
    turns
}

/// DV-74: who does not get a turn is told to come back, and it was no wrong password.
#[tokio::test]
async fn too_many_passwords_at_once() {
    let (_dir, app, _) = site(Settings::default());
    let turns = all_turns(&app).await;
    let form = [
        ("email", "bea@example.com"),
        ("display_name", "Bea"),
        ("password", PASSWORD),
    ];
    let start = Instant::now();
    let (mut one, mut other) = (Browser::new(&app), Browser::new(&app));
    let (login, register) = tokio::join!(
        one.login("ada@example.com", "wrong"),
        other.post("/register", &form)
    );
    assert!((5.0..15.0).contains(&start.elapsed().as_secs_f64()));
    for page in [login, register] {
        assert_eq!((page.status, &*page.retry_after), (503, "5"));
        let title = i18n::t(Lang::En, "layout.error.server_title");
        assert!(page.body.contains(&title));
    }
    let left = write(&app, |tx| {
        let failures = login_failures::count(tx, &Counter::email("ada@example.com"))?;
        let bea = users::by_email(tx, "bea@example.com");
        Ok((failures, bea.is_ok()))
    });
    assert_eq!(left, (0, false), "nothing is written");
    drop(turns);
    assert_eq!(one.login("ada@example.com", PASSWORD).await.status, 303);
}

/// Signed in or not, without the token of the forms nothing changes; with it every route goes on.
#[tokio::test]
async fn every_post_needs_the_token() {
    let (_dir, app, _) = site(Settings {
        passkeys: Some(passkeys::with()),
        mail: Some(crate::mail::tests::broken()),
        oidc: Some(crate::oidc::tests::provider("http://127.0.0.1:9", false)),
        admin_token: "a made-up admin token".into(),
        ..Settings::default()
    });
    let mut browser = Browser::new(&app);
    browser.login("ada@example.com", PASSWORD).await;
    let routes = include_str!("../../../../../contract/routes.tsv").lines();
    let routes = routes.map(|l| l.split('\t').collect::<Vec<_>>());
    let routes = routes.filter(|r| r[0] == "POST" && r[3] != "only" && r[2].contains("csrf"));
    let mut asked = 0;
    for route in routes.filter(|r| r[1] != "/logout") {
        let path = route[1].split("{section").next().unwrap();
        let path = path.replace(['{', '}'], "");
        browser.ip = [203, 0, 113, asked as u8];
        let page = browser.send("POST", &path, "a=1").await;
        assert_eq!(
            (page.status, page.body.trim()),
            (403, "CSRF verification failed"),
            "{path}"
        );
        let page = browser.post(&path, &[]).await;
        assert_ne!(page.body.trim(), "CSRF verification failed", "{path}");
        asked += 1;
    }
    assert!(asked > 100, "only {asked}");
}
