//! The sign-in with a provider, against the one of `oidc/tests.rs`: it names `u1`, Ada, unless a test
//! changes that.

use nutreek_store::identities;
use serde_json::json;

use super::second_step::{RECOVERY, turn_on, with_key};
use super::*;
use crate::oidc::tests::{Fake, Shape, provider};

const LINK: &str = "/auth/oidc/link";

async fn with(auto_create: bool, settings: Settings) -> (TempDir, Arc<App>, UserId, Fake) {
    let fake = Fake::new(Shape::default()).await;
    let oidc = Some(fake.provider(auto_create));
    let (dir, app, ada) = site(Settings { oidc, ..settings });
    (dir, app, ada, fake)
}

/// To the provider and back.
async fn trip(browser: &mut Browser<'_>, fake: &Fake) -> Page {
    let away = browser.get("/auth/oidc/start").await;
    assert_eq!(away.status, 303, "{}", away.error());
    browser.get(&fake.approve(&away.location)).await
}

/// The mark in the form of the page.
fn mark(page: &Page) -> &str {
    let (_, rest) = page.body.split_once("name=\"link\" value=\"").unwrap();
    rest.split('"').next().unwrap()
}

/// Opens the form and sends it.
async fn give(browser: &mut Browser<'_>, password: &str) -> Page {
    let form = browser.get(LINK).await;
    let fields = [("password", password), ("link", mark(&form))];
    browser.post(LINK, &fields).await
}

fn linked(app: &App) -> Vec<(i64, String)> {
    write(app, |tx| {
        let mut rows = tx.prepare("SELECT user_id, subject FROM user_identities ORDER BY id")?;
        let rows = rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
}

fn at(page: &Page) -> (u16, &str) {
    (page.status, &page.location)
}

#[tokio::test]
async fn linked_with_the_password_once() {
    let (_dir, app, ada, fake) = with(false, Settings::default()).await;
    let mut phone = Browser::new(&app);
    let asked = trip(&mut phone, &fake).await;
    assert_eq!(at(&asked), (303, LINK));
    assert!(!phone.is_in().await);
    let form = phone.get(LINK).await;
    assert_eq!(form.status, 200);
    assert!(
        form.body
            .contains("An account with ada@example.com already")
    );

    let wrong = give(&mut phone, "wrong").await;
    let error = error("invalid_credentials");
    assert_eq!((wrong.status, wrong.error()), (401, &*error));
    assert!(
        wrong.body.contains("ada@example.com"),
        "the page still says whose"
    );
    assert_eq!(
        (super::wrong(&app, "ada@example.com"), linked(&app)),
        (1, vec![])
    );

    let done = give(&mut phone, PASSWORD).await;
    assert_eq!(at(&done), (303, "/"));
    assert!(done.sets("nutreek_device").is_some());
    assert!(phone.is_in().await);
    assert_eq!(linked(&app), [(ada.get(), "u1".to_owned())]);
    assert_eq!(super::wrong(&app, "ada@example.com"), 0);

    // From now on without it, also when the email is another one, and with no second step (DV-08).
    fake.change(|shape| shape.token = json!({"email": "new@example.com"}));
    turn_on(&app, ada);
    let mut desk = Browser::new(&app);
    let done = trip(&mut desk, &fake).await;
    assert_eq!(at(&done), (303, "/"));
    assert!(done.sets("nutreek_device").is_some());
    assert!(desk.is_in().await);
}

/// DV-117: the password alone does not link when a code is due, as the identity would get in without one.
#[tokio::test]
async fn the_second_step_comes_before_the_link() {
    let (_dir, app, ada, fake) = with(false, with_key()).await;
    turn_on(&app, ada);
    let code = |code| [("method", "recovery"), ("code", code)];

    let mut thief = Browser::new(&app);
    trip(&mut thief, &fake).await;
    let done = give(&mut thief, PASSWORD).await;
    assert_eq!(at(&done), (303, "/login/2fa"));
    assert!(done.sets("nutreek_device").is_none());
    assert_eq!(linked(&app), []);
    let page = thief.post("/login/2fa", &code("wrong")).await;
    assert_eq!(page.status, 401);
    // The way around: the code left alone, and the provider again.
    let again = trip(&mut thief, &fake).await;
    assert_eq!(at(&again), (303, LINK));
    assert_eq!(
        thief.post("/login/2fa", &code(RECOVERY[0])).await.location,
        "/login"
    );
    assert!(!thief.is_in().await && linked(&app).is_empty());

    let mut phone = Browser::new(&app);
    trip(&mut phone, &fake).await;
    give(&mut phone, PASSWORD).await;
    assert_eq!(
        phone.get(LINK).await.location,
        "/login",
        "the password is given"
    );
    let done = phone.post("/login/2fa", &code(RECOVERY[0])).await;
    assert_eq!(at(&done), (303, "/"));
    assert!(phone.is_in().await);
    assert_eq!(linked(&app), [(ada.get(), "u1".to_owned())]);

    // The link that waited is dropped by a sign-in without the provider.
    write(&app, |tx| identities::unlink_all(tx, ada));
    let mut desk = Browser::new(&app);
    trip(&mut desk, &fake).await;
    give(&mut desk, PASSWORD).await;
    desk.login("ada@example.com", PASSWORD).await;
    let done = desk.post("/login/2fa", &code(RECOVERY[1])).await;
    assert_eq!((at(&done), linked(&app)), ((303, "/"), vec![]));

    // Somebody else got the identity while the code was due.
    turn_on(&app, ada);
    let mut late = Browser::new(&app);
    trip(&mut late, &fake).await;
    give(&mut late, PASSWORD).await;
    let issuer = &app.settings.oidc.as_ref().unwrap().config.issuer;
    write(&app, |tx| {
        let bea = users::create(tx, "bea@example.com", "x", "Bea")?;
        identities::link(tx, bea, issuer, "u1")
    });
    let done = late.post("/login/2fa", &code(RECOVERY[0])).await;
    let error = error("sso_already_linked");
    assert_eq!((done.status, done.error()), (409, &*error));
    assert!(!late.is_in().await);
}

/// DV-117: a new password unlinks everything, and the old one must not link again after that.
#[tokio::test]
async fn a_password_changed_while_it_is_checked() {
    let (_dir, app, ada, fake) = with(false, Settings::default()).await;
    let mut thief = Browser::new(&app);
    trip(&mut thief, &fake).await;
    let runs = app.passwords.runs.load(Relaxed);
    let change = async {
        while app.passwords.runs.load(Relaxed) == runs {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let set = app
            .db
            .write(move |tx| users::set_password(tx, ada, "$2a$12$another"));
        set.await.unwrap();
    };
    tokio::join!(give(&mut thief, PASSWORD), change);
    assert!(!thief.is_in().await && linked(&app).is_empty());
}

/// Waits until `is_so`, and then runs `sql` as another tab would.
async fn meanwhile(app: &App, is_so: impl Fn() -> bool, sql: &'static str) {
    while !is_so() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let done = app.db.write(move |tx| Ok(tx.execute(sql, [])?));
    assert_eq!(done.await.unwrap(), 1);
}

const SIGN_OUT: &str = "DELETE FROM user_sessions";

/// DV-118: a link that was ended while its password was checked is not made, and nobody gets in.
#[tokio::test]
async fn a_link_ended_while_the_password_is_checked() {
    let (_dir, app, ada, fake) = with(false, with_key()).await;
    // The second: another trip begins, in the same session until the provider answers.
    let ways = [SIGN_OUT, "UPDATE user_sessions SET data = '{}'"];
    for (second_step, sql) in ways.into_iter().flat_map(|w| [(false, w), (true, w)]) {
        write(&app, |tx| Ok(tx.execute(SIGN_OUT, [])?));
        if second_step {
            turn_on(&app, ada);
        }
        let mut browser = Browser::new(&app);
        trip(&mut browser, &fake).await;
        let runs = app.passwords.runs.load(Relaxed);
        let is_so = || app.passwords.runs.load(Relaxed) > runs;
        let (page, ()) = tokio::join!(give(&mut browser, PASSWORD), meanwhile(&app, is_so, sql));
        assert_eq!(at(&page), (303, "/login"), "{second_step} {sql}");
        assert!(page.sets("nutreek_session").is_none());
        assert!(!browser.is_in().await && linked(&app).is_empty());
    }
}

/// DV-118: the same for a trip that was ended while the provider, or the password of a new account, took
/// its time. The browser may have another session by then, which must stay.
#[tokio::test]
async fn a_trip_ended_on_the_way_back() {
    let (_dir, app, ada, fake) = with(true, Settings::default()).await;
    let issuer = &app.settings.oidc.as_ref().unwrap().config.issuer;
    write(&app, |tx| identities::link(tx, ada, issuer, "u0"));
    let people = [
        json!({"sub": "u0"}),
        json!({"sub": "u1"}),
        json!({"sub": "u2", "email": "bea@example.com"}),
    ];
    let before = linked(&app);
    for (token, while_hashing) in people
        .iter()
        .map(|p| (p, false))
        .chain([(&people[2], true)])
    {
        fake.change(|s| {
            s.token = token.clone();
            s.slow = Duration::from_millis(if while_hashing { 0 } else { 300 });
        });
        let mut browser = Browser::new(&app);
        let away = browser.get("/auth/oidc/start").await;
        let back = fake.approve(&away.location);
        let (tokens, runs) = (fake.tokens(), app.passwords.runs.load(Relaxed));
        let is_so = || match while_hashing {
            true => app.passwords.runs.load(Relaxed) > runs,
            false => fake.tokens() > tokens,
        };
        let (page, ()) = tokio::join!(browser.get(&back), meanwhile(&app, is_so, SIGN_OUT));
        assert_eq!(at(&page), (303, "/login"), "{token} {while_hashing}");
        assert!(page.sets("nutreek_session").is_none());
        assert_eq!(linked(&app), before);
        let count = "SELECT count(*) FROM users";
        let users = write(&app, |tx| {
            Ok(tx.query_row(count, [], |r| r.get::<_, i64>(0))?)
        });
        assert_eq!(users, 1);
    }
}

const START: &str = "/auth/oidc/start";

/// DV-118: a sign-in in another tab ends also a start that waits for the provider, and its cookie stays,
/// also when the start had written down the use of its session.
#[tokio::test]
async fn a_start_that_waits() {
    let (_dir, app, _, fake) = with(false, Settings::default()).await;
    let mut browser = Browser::new(&app);
    trip(&mut browser, &fake).await;
    write(&app, |tx| {
        Ok(tx.execute("UPDATE user_sessions SET expires_at = expires_at - 300", [])?)
    });
    fake.change(|s| s.slow = Duration::from_millis(300));
    let described = fake.described();
    let is_so = || fake.described() > described;
    let (page, ()) = tokio::join!(browser.get(START), meanwhile(&app, is_so, SIGN_OUT));
    assert_eq!(at(&page), (303, "/login"));
    assert!(page.sets("nutreek_session").is_none());
}

/// DV-118: of two clicks on the button the later one counts, whichever the provider answers first.
#[tokio::test]
async fn two_clicks() {
    let (_dir, app, _, fake) = with(false, Settings::default()).await;
    let slow_by = |ms| fake.change(|s| s.slow = Duration::from_millis(ms));
    // Neither is answered at once: the second click has to be read while the first one still waits.
    for (slow, then) in [(600, 200), (200, 600)] {
        write(&app, |tx| Ok(tx.execute(SIGN_OUT, [])?));
        slow_by(0);
        let mut first = Browser::new(&app);
        trip(&mut first, &fake).await;
        let mut second = Browser::new(&app);
        second.cookies = first.cookies.clone();

        slow_by(slow);
        let described = fake.described();
        let click = async {
            while fake.described() == described {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            slow_by(then);
            second.get(START).await
        };
        let (one, two) = tokio::join!(first.get(START), click);
        slow_by(0);
        let rows = "SELECT count(*) FROM user_sessions";
        let rows = write(&app, |tx| {
            Ok(tx.query_row(rows, [], |r| r.get::<_, i64>(0))?)
        });
        assert_eq!(rows, 1, "none is left that a sign-in would not end");
        if slow > then {
            assert_eq!(at(&one), (303, "/login"));
            assert!(one.sets("nutreek_session").is_none());
        } else {
            let page = first.get(&fake.approve(&one.location)).await;
            assert_eq!(page.status, 401, "it was replaced");
        }
        let page = second.get(&fake.approve(&two.location)).await;
        assert_eq!(at(&page), (303, LINK));
    }
}

#[tokio::test]
async fn an_account_with_another_identity() {
    let (_dir, app, ada, fake) = with(false, Settings::default()).await;
    let issuer = &app.settings.oidc.as_ref().unwrap().config.issuer;
    write(&app, |tx| identities::link(tx, ada, issuer, "u0"));
    let mut browser = Browser::new(&app);
    trip(&mut browser, &fake).await;
    let page = give(&mut browser, PASSWORD).await;
    let error = error("sso_already_linked");
    assert_eq!((page.status, page.error()), (409, &*error));
    assert!(!browser.is_in().await);
    assert_eq!(browser.get(LINK).await.location, "/login", "it is over");
    assert_eq!(linked(&app), [(ada.get(), "u0".to_owned())]);
}

#[tokio::test]
async fn somebody_new() {
    // DV-120: the registration has no say in it.
    for (auto_create, registration_closed) in [(false, false), (true, false), (true, true)] {
        let settings = Settings {
            registration_closed,
            ..Settings::default()
        };
        let (_dir, app, _, fake) = with(auto_create, settings).await;
        let name = "è".repeat(70);
        fake.change(|s| s.token = json!({"sub": "u2", "email": "Bea@example.com", "name": name}));
        let mut browser = Browser::new(&app);
        let page = trip(&mut browser, &fake).await;
        if !auto_create {
            let error = error("sso_no_account");
            assert_eq!((page.status, page.error()), (401, &*error));
            assert!(!browser.is_in().await && linked(&app).is_empty());
            continue;
        }
        assert_eq!(at(&page), (303, "/onboarding"));
        assert!(browser.is_in().await && page.sets("nutreek_device").is_some());
        let bea = write(&app, |tx| users::by_email(tx, "bea@example.com"));
        assert_eq!(bea.display_name, "è".repeat(64));
        assert!(bea.password_hash.starts_with("$2a$12$"));
        assert_eq!(linked(&app), [(bea.id, "u2".to_owned())]);

        // Not an address: no account, and no page of a failure.
        fake.change(|s| s.token = json!({"sub": "u3", "email": "Eve <eve@example.com>"}));
        let page = trip(&mut Browser::new(&app), &fake).await;
        let error = error("sso_no_email");
        assert_eq!((page.status, page.error()), (401, &*error));
        assert_eq!(linked(&app).len(), 1);
    }
}

#[tokio::test]
async fn trips_that_fail() {
    let (_dir, app, _, fake) = with(true, Settings::default()).await;
    let failed = error("sso_failed");
    let mut browser = Browser::new(&app);
    let page = browser.get("/auth/oidc/callback?code=good&state=").await;
    assert_eq!((page.status, page.error()), (401, &*failed), "no trip");
    for change in [
        |back: &str| format!("{back}x"),
        |back: &str| back.replace("code=good", "code="),
        |back: &str| back.replace("code=good", "code=bad"),
        |back: &str| format!("{back}&error=access_denied"),
    ] {
        let away = browser.get("/auth/oidc/start").await;
        let back = fake.approve(&away.location);
        let page = browser.get(&change(&back)).await;
        assert_eq!((page.status, page.error()), (401, &*failed));
        let page = browser.get(&back).await;
        assert_eq!((page.status, page.error()), (401, &*failed), "it was used");
    }
    fake.change(|s| s.token = json!({"email_verified": false}));
    let page = trip(&mut browser, &fake).await;
    assert_eq!((page.status, page.error()), (401, &*error("sso_no_email")));
    assert!(linked(&app).is_empty());

    let (_dir, app, _) = site(Settings {
        oidc: Some(provider("http://127.0.0.1:9", true)),
        ..Settings::default()
    });
    let page = Browser::new(&app).get("/auth/oidc/start").await;
    assert_eq!((page.status, page.error()), (401, &*failed), "it is down");
}

/// DV-118: a session that somebody else put into the browser gets neither the trip nor the link.
#[tokio::test]
async fn a_planted_session() {
    let (_dir, app, _, fake) = with(false, Settings::default()).await;
    let mut thief = Browser::new(&app);
    thief.get("/auth/oidc/start").await;
    let planted = thief.cookies["nutreek_session"].clone();

    let mut victim = Browser::new(&app);
    let cookie = ("nutreek_session".to_owned(), planted);
    victim.cookies.extend([cookie]);
    let away = victim.get("/auth/oidc/start").await;
    let back = fake.approve(&away.location);
    let page = thief.get(&back).await;
    assert_eq!(page.status, 401, "the trip is not the thief's");
    let on_trip = victim.cookies["nutreek_session"].clone();
    assert_eq!(at(&victim.get(&back).await), (303, LINK));
    // Nor who had the session of the trip.
    thief.cookies.insert("nutreek_session".into(), on_trip);
    assert_eq!(thief.get(LINK).await.location, "/login");
    assert_eq!(victim.get(LINK).await.status, 200);
}

/// DV-118: the form is for one link, and any other sign-in ends what is pending.
#[tokio::test]
async fn another_trip_under_an_open_form() {
    let (_dir, app, ada, fake) = with(false, Settings::default()).await;
    let hash = write(&app, |tx| Ok(users::get(tx, ada)?.password_hash));
    write(&app, |tx| {
        users::create(tx, "bea@example.com", &hash, "Bea")
    });
    let mut browser = Browser::new(&app);
    trip(&mut browser, &fake).await;
    let first = browser.get(LINK).await;
    fake.change(|s| s.token = json!({"sub": "u2", "email": "bea@example.com"}));
    trip(&mut browser, &fake).await;
    for of in [mark(&first), ""] {
        let fields = [("password", PASSWORD), ("link", of)];
        assert_eq!(at(&browser.post(LINK, &fields).await), (303, LINK));
    }
    assert!(linked(&app).is_empty() && !browser.is_in().await);

    // Signed in meanwhile in another tab.
    let away = browser.get("/auth/oidc/start").await;
    let back = fake.approve(&away.location);
    assert_eq!(
        browser.get(LINK).await.location,
        "/login",
        "a trip ends the link"
    );
    browser.login("ada@example.com", PASSWORD).await;
    assert_eq!(at(&browser.get(&back).await), (303, "/"));
    assert_eq!(at(&browser.get("/auth/oidc/start").await), (303, "/"));
    assert_eq!(browser.get(LINK).await.location, "/login");
    assert!(browser.is_in().await && linked(&app).is_empty());
}

#[tokio::test]
async fn passwords_on_the_form() {
    let (_dir, app, _, fake) = with(false, Settings::default()).await;
    let mut browser = Browser::new(&app);
    trip(&mut browser, &fake).await;
    let mark = mark(&browser.get(LINK).await).to_owned();
    let form = |password| [("password", password), ("link", &*mark)];
    let many = error("too_many_attempts");
    // Of the address.
    for i in 0..6 {
        browser.ip = [192, 0, 2, 0];
        let page = browser.post(LINK, &form("wrong")).await;
        assert_eq!(page.status, if i < 5 { 401 } else { 429 });
        assert_eq!(page.error() == many, i == 5);
    }
    // Of the account (DV-13): with those before, ten.
    browser.ip = [203, 0, 113, 0];
    while wrong(&app, "ada@example.com") < 10 {
        assert_eq!(browser.post(LINK, &form("wrong")).await.status, 401);
    }
    let page = browser.post(LINK, &form(PASSWORD)).await;
    assert_eq!((page.status, page.error()), (429, &*many));

    // The account goes: nobody to ask.
    write(&app, |tx| Ok(tx.execute("DELETE FROM login_failures", [])?));
    write(&app, |tx| Ok(tx.execute("DELETE FROM users", [])?));
    assert_eq!(
        at(&browser.post(LINK, &form(PASSWORD)).await),
        (303, "/login")
    );
}
