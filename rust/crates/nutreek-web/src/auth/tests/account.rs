//! The settings of the account. Every password asked again counts for the limit of its session, five a
//! minute.

use nutreek_store::api_tokens;
use tokio::time::sleep;

use super::*;

const PAGE: &str = "/settings/account";
const NEW: &str = "another made-up one";
const BUSY: Duration = Duration::from_millis(500);

pub(super) async fn signed_in(app: &Arc<App>) -> Browser<'_> {
    let mut browser = Browser::new(app);
    let page = browser.login("ada@example.com", PASSWORD).await;
    assert_eq!(page.status, 303);
    browser
}

fn change<'a>(current: &'a str, new: &'a str, again: &'a str) -> [(&'static str, &'a str); 3] {
    [
        ("current_password", current),
        ("new_password", new),
        ("confirm_password", again),
    ]
}

/// The text of the message in red, and the form it is in.
fn alert(page: &Page) -> (&str, &str) {
    let (before, rest) = page
        .body
        .split_once("text-danger px-3 py-2\">")
        .expect("a message");
    let form = before.rsplit_once("action=\"").unwrap().1;
    let text = rest.split('<').next().unwrap();
    (form.split('"').next().unwrap(), text)
}

pub(super) fn say(key: &str) -> String {
    i18n::t(Lang::En, key).replace('\'', "&#39;")
}

pub(super) fn hash(app: &App, user: UserId) -> String {
    write(app, |tx| Ok(users::get(tx, user)?.password_hash))
}

fn token(app: &App, user: UserId, name: &str) -> String {
    write(app, |tx| api_tokens::create(tx, user, name, [7; 32]))
}

fn names(app: &App, user: UserId) -> Vec<String> {
    let list = write(app, |tx| api_tokens::list(tx, user));
    list.into_iter().map(|t| t.name).collect()
}

#[tokio::test]
async fn the_page() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = Browser::new(&app);
    assert_eq!(browser.get(PAGE).await.location, "/login");
    browser.login("ada@example.com", PASSWORD).await;
    write(&app, |tx| {
        users::set_setting(tx, ada, users::Setting::KeepAwake, true)?;
        api_tokens::create(tx, ada, "\"><i>'", [7; 32])?;
        let sql = "UPDATE api_tokens SET created_at = '2026-10-12 23:59:59'";
        Ok(tx.execute(sql, [])?)
    });
    browser.cookies.insert("tema_modo".into(), "scuro".into());
    browser.cookies.insert("tema_colore".into(), "mare".into());
    let page = browser.get(PAGE).await;
    assert_eq!(page.status, 200);
    for part in [
        "data-mode=\"scuro\" data-accent=\"mare\"",
        "content=\"#1D6FA5\"",
        "data-keep-awake=\"1\"",
        "<a href=\"/tu\" class=\"nav-link is-active\" aria-current=\"page\">",
        "<span class=\"truncate\">Ada</span>",
        ">ada@example.com</p>",
        ">12 October</span>",
        &say("auth.flash.logged_in"),
        &say("settings.tokens.never"),
        "maxlength=\"100\"",
    ] {
        assert!(page.body.contains(part), "{part}");
    }
    assert!(!page.body.contains("\"><i>"));
    assert!(!page.body.contains("Premium</span>"));
    assert!(!page.body.contains("role=\"alert\" class=\"rounded"));
    let forms = page.body.matches("name=\"csrf_token\" value=\"").count();
    assert_eq!(forms, 5, "the shell and four forms");
    assert!(!page.body.contains("name=\"csrf_token\" value=\"\""));

    let again = browser.get(PAGE).await;
    assert!(!again.body.contains(&say("auth.flash.logged_in")), "once");
    let changed = say("settings.password.changed");
    assert!(!again.body.contains(&changed));
    let page = browser.get("/settings/account?ok=password").await;
    assert!(page.body.contains(&changed));
    for path in ["/settings", "/settings/app"] {
        assert_eq!(browser.get(path).await.status, 501, "{path}");
    }
}

/// The checks in their order, and the limit that both forms share.
#[tokio::test]
async fn a_refused_password() {
    let (_dir, app, ada) = site(Settings::default());
    token(&app, ada, "Home Assistant");
    let before = hash(&app, ada);
    let mut browser = signed_in(&app).await;
    let long = "è".repeat(37);
    for (current, new, again, want) in [
        ("wrong", "short", "", "settings.password.err_current"),
        (PASSWORD, "1234567", "", "settings.password.err_short"),
        (PASSWORD, &long, NEW, "settings.password.err_mismatch"),
        (PASSWORD, &long, &long, "auth.error.password_long"),
    ] {
        let form = change(current, new, again);
        let page = browser.post("/settings/password", &form).await;
        assert_eq!(page.status, 422, "{want}");
        assert_eq!(alert(&page), ("/settings/password", &*say(want)));
        assert!(!page.body.contains(PASSWORD) && !page.body.contains(NEW));
        assert!(page.body.contains("Home Assistant"), "the tokens stay");
    }
    let page = browser
        .post("/settings/delete-account", &[("password", "wrong")])
        .await;
    let want = say("settings.delete.err_password");
    assert_eq!(page.status, 422);
    assert_eq!(alert(&page), ("/settings/delete-account", &*want));

    // The sixth try, also with the right password: no work, no change.
    let runs = app.passwords.runs.load(Relaxed);
    let too_many = error("too_many_attempts");
    let page = browser
        .post("/settings/password", &change(PASSWORD, NEW, NEW))
        .await;
    assert_eq!(page.status, 429);
    assert_eq!(alert(&page), ("/settings/password", &*too_many));
    let page = browser
        .post("/settings/delete-account", &[("password", PASSWORD)])
        .await;
    assert_eq!(page.status, 429);
    assert_eq!(alert(&page), ("/settings/delete-account", &*too_many));
    assert_eq!(app.passwords.runs.load(Relaxed), runs);

    // Another session goes on, up to the twenty tries of the account: five are made, and those that
    // were refused above do not count.
    for _ in 5..19 {
        assert!(app.limits.account_password.count(ada.get(), Instant::now()));
    }
    let mut other = signed_in(&app).await;
    for status in [422, 429] {
        let page = other
            .post("/settings/delete-account", &[("password", "wrong")])
            .await;
        assert_eq!(page.status, status);
    }
    assert_eq!(hash(&app, ada), before);

    // Of this account only.
    let mut eve = Browser::new(&app);
    let form = [
        ("email", "eve@example.com"),
        ("display_name", "Eve"),
        ("password", PASSWORD),
    ];
    eve.post("/register", &form).await;
    let page = eve
        .post("/settings/password", &change(PASSWORD, NEW, PASSWORD))
        .await;
    let want = say("settings.password.err_mismatch");
    assert_eq!((page.status, alert(&page).1), (422, &*want));
    let page = eve
        .post("/settings/password", &change(PASSWORD, NEW, NEW))
        .await;
    assert_eq!(page.status, 303);
}

#[tokio::test]
async fn a_changed_password() {
    let (_dir, app, ada) = site(Settings::default());
    let api = token(&app, ada, "Home Assistant");
    let mut phone = signed_in(&app).await;
    let mut desk = signed_in(&app).await;
    let mut copy = Browser::new(&app);
    copy.cookies = phone.cookies.clone();
    assert!(copy.is_in().await);
    lock(&app, "ada@example.com").await;
    let page = phone
        .post("/settings/password", &change(PASSWORD, NEW, NEW))
        .await;
    let done = "/settings/account?ok=password";
    assert_eq!((page.status, &*page.location), (303, done));
    assert!(page.sets("nutreek_device").is_some());
    assert_eq!(wrong(&app, "ada@example.com"), 0);

    assert!(page.sets("nutreek_session").is_some());
    assert!(phone.is_in().await && !desk.is_in().await);
    assert!(!copy.is_in().await, "the old cookie of this browser");
    let used = app
        .db
        .read_blocking(|c| api_tokens::authenticate(c, &api))
        .unwrap();
    assert_eq!(used, ada, "the tokens stay");

    // This browser is still a known one, the other is not any more.
    lock_with(&app, "ada@example.com", NEW).await;
    assert_eq!(desk.login("ada@example.com", NEW).await.status, 429);
    phone.post("/logout", &[]).await;
    let page = phone.login("ada@example.com", PASSWORD).await;
    assert_eq!(page.status, 401, "the old one");
    assert_eq!(phone.login("ada@example.com", NEW).await.status, 303);
}

/// Between the check of the password and the write, another request changes it or ends the session.
#[tokio::test]
async fn the_password_changes_meanwhile() {
    let (_dir, app, ada) = site(Settings::default());
    let first = password::hash(PASSWORD, [1; 16]);
    let other = password::hash(NEW, [2; 16]);
    let new = change(PASSWORD, "a third one", "a third one");
    for (path, form) in [
        ("/settings/password", &new[..]),
        ("/settings/delete-account", &[("password", PASSWORD)]),
    ] {
        for signed_out in [false, true] {
            write(&app, |tx| users::set_password(tx, ada, &first));
            let mut browser = signed_in(&app).await;
            let turns = all_turns(&app).await;
            let (page, ()) = tokio::join!(browser.post(path, form), async {
                sleep(BUSY).await; // it waits for its turn by now
                write(&app, |tx| match signed_out {
                    true => Ok(tx.execute("DELETE FROM user_sessions", []).map(drop)?),
                    false => users::set_password(tx, ada, &other),
                });
                drop(turns);
            });
            let case = format!("{path}, signed out {signed_out}");
            assert_eq!((page.status, &*page.location), (303, "/login"), "{case}");
            let kept = if signed_out { &first } else { &other };
            assert_eq!(&hash(&app, ada), kept, "{case}");
            assert!(!browser.is_in().await, "{case}");
        }
    }
}

/// The account ends, its password changes or the session ends while a request that was let in waits
/// for the database.
#[tokio::test]
async fn the_account_changes_meanwhile() {
    for (revoke, change) in [
        (false, "password"),
        (false, "account"),
        (false, "session"),
        (true, "password"),
        (true, "account"),
        (true, "session"),
    ] {
        let (_dir, app, ada) = site(Settings::default());
        token(&app, ada, "Old");
        let id = write(&app, |tx| api_tokens::list(tx, ada))[0].id;
        let path = match revoke {
            true => format!("/settings/api-tokens/{id}/revoke"),
            false => "/settings/api-tokens".to_owned(),
        };
        let mut browser = signed_in(&app).await;
        let other = password::hash(NEW, [2; 16]);
        let db = app.db.clone();
        let (held, holding) = tokio::sync::oneshot::channel();
        let meanwhile = tokio::spawn(async move {
            db.write(move |tx| {
                let _ = held.send(()); // the writer is taken: the request can only wait for it
                std::thread::sleep(BUSY);
                match change {
                    "password" => users::set_password(tx, ada, &other),
                    "session" => Ok(tx.execute("DELETE FROM user_sessions", []).map(drop)?),
                    _ => {
                        users::delete(tx, ada)?;
                        users::create(tx, "eve@example.com", &other, "Eve").map(drop)
                    }
                }
            })
            .await
        });
        holding.await.unwrap();
        let page = browser.post(&path, &[("name", "New")]).await;
        meanwhile.await.unwrap().unwrap();
        let case = format!("revoke {revoke}, {change}");
        assert_eq!((page.status, &*page.location), (303, "/login"), "{case}");
        let left: &[&str] = if change == "account" { &[] } else { &["Old"] };
        assert_eq!(names(&app, ada), left, "{case}");
    }
}

/// Nor is there a page with an error when the account is gone.
#[tokio::test]
async fn no_page_of_an_account_that_is_gone() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let turns = all_turns(&app).await;
    let form = change("wrong", NEW, NEW);
    let (page, ()) = tokio::join!(browser.post("/settings/password", &form), async {
        sleep(BUSY).await; // it waits for its turn by now
        write(&app, |tx| users::delete(tx, ada));
        drop(turns);
    });
    assert_eq!((page.status, &*page.location), (303, "/login"));
}

#[tokio::test]
async fn a_deleted_account() {
    let (_dir, app, ada) = site(Settings::default());
    let mut eve = Browser::new(&app);
    let form = [
        ("email", "eve@example.com"),
        ("display_name", "Eve"),
        ("password", PASSWORD),
    ];
    eve.post("/register", &form).await;
    token(&app, ada, "Home Assistant");
    let mut phone = signed_in(&app).await;
    let mut desk = signed_in(&app).await;
    let page = phone
        .post("/settings/delete-account", &[("password", PASSWORD)])
        .await;
    assert_eq!((page.status, &*page.location), (303, "/"));
    let cookie = page.sets("nutreek_session=;").unwrap();
    assert!(cookie.contains("Max-Age=0"));
    let left = write(&app, |tx| {
        let count = |sql| tx.query_row(sql, [ada.get()], |r| r.get::<_, i64>(0));
        Ok([
            count("SELECT count(*) FROM users WHERE id = ?")?,
            count("SELECT count(*) FROM user_sessions WHERE user_id = ?")?,
            count("SELECT count(*) FROM api_tokens WHERE user_id = ?")?,
        ])
    });
    assert_eq!(left, [0, 0, 0]);
    assert!(!phone.is_in().await && !desk.is_in().await && eve.is_in().await);
    assert_eq!(phone.login("ada@example.com", PASSWORD).await.status, 401);
}

/// Go says so in the first form and takes it for a wrong password in the second.
#[tokio::test]
async fn a_stored_password_that_is_no_hash() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    write(&app, |tx| {
        users::set_password(tx, ada, "not a hash")?;
        let sql = "UPDATE user_sessions SET password_stamp = ?";
        Ok(tx.execute(sql, [password::stamp("not a hash")])?)
    });
    let page = browser
        .post("/settings/password", &change(PASSWORD, NEW, NEW))
        .await;
    assert_eq!(page.status, 500);
    assert!(page.body.contains(&say("layout.error.server_title")));
    assert!(page.body.contains("id=\"bottom-nav\"") && !page.body.contains("not a hash"));
    let page = browser
        .post("/settings/delete-account", &[("password", PASSWORD)])
        .await;
    assert_eq!(page.status, 422);
}

/// DV-74, with the layout of who is signed in.
#[tokio::test]
async fn no_turn_for_the_password() {
    let (_dir, app, ada) = site(Settings::default());
    let before = hash(&app, ada);
    let (mut one, mut other) = (signed_in(&app).await, signed_in(&app).await);
    let turns = all_turns(&app).await;
    let new = change(PASSWORD, NEW, NEW);
    let (changed, deleted) = tokio::join!(
        one.post("/settings/password", &new),
        other.post("/settings/delete-account", &[("password", PASSWORD)])
    );
    drop(turns);
    for page in [changed, deleted] {
        assert_eq!((page.status, &*page.retry_after), (503, "5"));
        assert!(page.body.contains("id=\"bottom-nav\""));
    }
    assert_eq!(hash(&app, ada), before);
}

#[tokio::test]
async fn tokens_for_the_api() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let long = "è".repeat(100);
    for (name, status) in [
        ("", 303),
        (&*format!("{long}a"), 303),
        (" ", 200),
        (&*long, 200),
        ("<i>Casa</i>", 200),
    ] {
        let page = browser
            .post("/settings/api-tokens", &[("name", name)])
            .await;
        assert_eq!(page.status, status, "{name}");
        if status == 303 {
            assert_eq!(page.location, PAGE);
            continue;
        }
        assert!(page.cache.contains(&"no-store".to_owned()));
        assert!(!page.body.contains("<i>"));
        let (_, shown) = page.body.split_once("select-all\">").unwrap();
        let shown = shown.split('<').next().unwrap();
        assert_eq!(shown.len(), "nutreek_".len() + 64);
        let used = app.db.read_blocking(|c| api_tokens::authenticate(c, shown));
        assert_eq!(used.unwrap(), ada);
        assert!(!browser.get(PAGE).await.body.contains(shown), "once");
    }
    assert_eq!(names(&app, ada), ["<i>Casa</i>", &*long, " "]);

    let eve = write(&app, |tx| users::create(tx, "eve@example.com", "", "Eve"));
    token(&app, eve, "Of Eve");
    let id = |user| write(&app, |tx| api_tokens::list(tx, user))[0].id;
    let theirs = id(eve).to_string();
    let mine = id(ada).to_string();
    for (id, status) in [
        ("x", 404),
        ("9223372036854775808", 404),
        ("999", 303),
        (&*theirs, 303),
        (&*mine, 303),
    ] {
        let path = format!("/settings/api-tokens/{id}/revoke");
        let page = browser.post(&path, &[]).await;
        assert_eq!(page.status, status, "{id}");
        assert_eq!(page.location, if status == 303 { PAGE } else { "" });
    }
    assert_eq!(names(&app, eve), ["Of Eve"]);
    assert_eq!(names(&app, ada), [&*long, " "]);
}

/// DV-82.
#[tokio::test]
async fn at_most_twenty_tokens() {
    let (_dir, app, ada) = site(Settings::default());
    let last = write(&app, |tx| {
        for i in 1..20 {
            api_tokens::create(tx, ada, "One", [i; 32])?;
        }
        api_tokens::create(tx, ada, "Last", [20; 32])
    });
    let mut browser = signed_in(&app).await;
    let form = [("name", "New")];
    let page = browser.post("/settings/api-tokens", &form).await;
    assert_eq!(page.status, 422);
    let (section, rest) = page.body.split_once("text-danger px-3 py-2\">").unwrap();
    assert!(section.contains("id=\"token\"") && !section.contains("select-all"));
    assert!(rest.starts_with(&say("settings.tokens.limit")));
    assert!(rest.contains("Last"), "the list is there");
    assert_eq!(names(&app, ada).len(), 20);

    // One more from before the limit: all of them work.
    write(&app, |tx| {
        let sql = "INSERT INTO api_tokens (user_id, name, token_hash) VALUES (?, 'Old', 'x')";
        Ok(tx.execute(sql, [ada.get()])?)
    });
    let used = app.db.read_blocking(|c| api_tokens::authenticate(c, &last));
    assert_eq!(used.unwrap(), ada);
    let ids = write(&app, |tx| api_tokens::list(tx, ada));
    for (token, status) in [(&ids[0], 422), (&ids[1], 200)] {
        let path = format!("/settings/api-tokens/{}/revoke", token.id);
        browser.post(&path, &[]).await;
        let page = browser.post("/settings/api-tokens", &form).await;
        assert_eq!(page.status, status);
    }
}

/// The page and the guard of the route agree.
#[tokio::test]
async fn tokens_without_the_feature() {
    let (_dir, app, ada) = site(Settings {
        premium: true,
        ..Settings::default()
    });
    token(&app, ada, "From before");
    let mut browser = signed_in(&app).await;
    let page = browser.get(PAGE).await;
    assert!(page.body.contains("Premium</span>"));
    assert!(page.body.contains("href=\"/upgrade\""));
    assert!(!page.body.contains("action=\"/settings/api-tokens\""));
    assert!(page.body.contains("/revoke\""), "the old ones can go");
    let page = browser
        .post("/settings/api-tokens", &[("name", "New")])
        .await;
    assert_eq!(page.status, 403);
    assert_eq!(names(&app, ada), ["From before"]);

    write(&app, |tx| {
        let sql = "INSERT INTO subscriptions (user_id, status) VALUES (?, 'active')";
        Ok(tx.execute(sql, [ada.get()])?)
    });
    let page = browser.get(PAGE).await;
    assert!(page.body.contains("action=\"/settings/api-tokens\""));
    let page = browser
        .post("/settings/api-tokens", &[("name", "New")])
        .await;
    assert_eq!(page.status, 200);
}
