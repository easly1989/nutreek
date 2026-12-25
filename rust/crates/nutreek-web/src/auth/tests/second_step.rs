//! The code after the password. The secrets and the codes are made up.

use nutreek_domain::mfa;
use nutreek_domain::sealed::SecretBox;

use super::account::say;
use super::*;

pub(super) const RECOVERY: [&str; 2] = ["aaaaa-22222", "bbbbb-33333"];
/// Never right, and never by chance: it is too short.
pub(super) const WRONG: &str = "12345";
const RAW: [u8; 20] = *b"12345678901234567890";

pub(super) fn sealer() -> SecretBox {
    SecretBox::new(&"5a".repeat(32)).unwrap()
}

pub(super) fn with_key() -> Settings {
    Settings {
        secret: Some(sealer()),
        ..Settings::default()
    }
}

pub(super) fn step() -> i64 {
    Timestamp::now().as_second() / 30
}

/// Turns the app of the account on, with two recovery codes.
pub(super) fn turn_on(app: &App, user: UserId) {
    let sealed = sealer().seal(&mfa::secret(RAW), [9; 12]).unwrap();
    let codes = RECOVERY.map(|c| ("salt".to_owned(), c.to_owned()));
    write(app, |tx| {
        two_factor::set_pending_totp(tx, user, &sealed)?;
        two_factor::enable_totp(tx, user, 0)?;
        two_factor::replace_recovery_codes(tx, user, &codes)
    });
}

pub(super) fn methods(app: &App, user: UserId) -> two_factor::State {
    app.db.read_blocking(|c| two_factor::get(c, user)).unwrap()
}

pub(super) fn codes_left(app: &App, user: UserId) -> i64 {
    let left = app
        .db
        .read_blocking(|c| two_factor::recovery_codes_left(c, user));
    left.unwrap()
}

/// After the right password.
async fn asked<'a>(app: &'a Arc<App>) -> Browser<'a> {
    let mut browser = Browser::new(app);
    let page = browser.login("ada@example.com", PASSWORD).await;
    assert_eq!((page.status, &*page.location), (303, "/login/2fa"));
    browser
}

async fn give(browser: &mut Browser<'_>, method: &str, code: &str) -> Page {
    let form = [("method", method), ("code", code)];
    browser.post("/login/2fa", &form).await
}

fn wrong_code(left: i64) -> String {
    i18n::fill(
        Lang::En,
        "security.mfa.err_code",
        &[("Left", &left.to_string())],
    )
}

#[tokio::test]
async fn a_code_after_the_password() {
    let (_dir, app, ada) = site(with_key());
    turn_on(&app, ada);
    let mut browser = Browser::new(&app);
    assert_eq!(browser.login("ada@example.com", "wrong").await.status, 401);
    let page = browser.login("ada@example.com", PASSWORD).await;
    assert_eq!((page.status, &*page.location), (303, "/login/2fa"));
    assert!(page.sets("nutreek_device").is_none(), "nobody is in yet");
    assert!(!browser.is_in().await);
    let away = browser.get("/settings/account").await;
    assert_eq!((away.status, &*away.location), (303, "/login"));
    let before = browser.cookies["nutreek_session"].clone();

    let form = browser.get("/login/2fa").await;
    assert_eq!(form.status, 200);
    assert!(form.body.contains("name=\"method\" value=\"totp\""));
    assert!(form.body.contains("/login/2fa?m=recovery"));
    assert!(!form.body.contains("/login/2fa/email"), "not built yet");
    let other = browser.get("/login/2fa?m=recovery").await;
    assert!(other.body.contains("name=\"method\" value=\"recovery\""));
    assert!(other.body.contains("/login/2fa?m=totp"));

    let page = give(&mut browser, "totp", WRONG).await;
    assert_eq!((page.status, page.error()), (401, &*wrong_code(4)));
    let step = step();
    let page = give(&mut browser, "totp", &mfa::code(&RAW, step)).await;
    assert_eq!((page.status, &*page.location), (303, "/"));
    assert!(page.sets("nutreek_device").is_some());
    assert!(browser.is_in().await);
    assert_ne!(browser.cookies["nutreek_session"], before);
    let mut copy = Browser::new(&app);
    copy.cookies.insert("nutreek_session".into(), before);
    assert!(!copy.is_in().await);
    assert_eq!(copy.get("/login/2fa").await.location, "/login");
    let after = methods(&app, ada);
    assert_eq!((after.last_step, after.failed), (step, 0));

    // Once: the next one works, and an older one after it does not.
    let mut desk = asked(&app).await;
    let page = give(&mut desk, "totp", &mfa::code(&RAW, step)).await;
    assert_eq!((page.status, page.error()), (401, &*wrong_code(4)));
    let page = give(&mut desk, "", &mfa::code(&RAW, step + 1)).await;
    assert_eq!(page.status, 303);
    assert!(desk.is_in().await && browser.is_in().await);
}

#[tokio::test]
async fn a_recovery_code() {
    let (_dir, app, ada) = site(with_key());
    turn_on(&app, ada);
    let mut browser = asked(&app).await;
    // One is no code of the app.
    assert_eq!(give(&mut browser, "totp", RECOVERY[0]).await.status, 401);
    let page = give(&mut browser, "recovery", "zzzzz-22222").await;
    assert_eq!((page.status, page.error()), (401, &*wrong_code(3)));
    assert!(page.body.contains("name=\"method\" value=\"recovery\""));
    assert!(!page.body.contains("zzzzz"));
    let page = give(&mut browser, "recovery", " AAAAA 22222 ").await;
    assert_eq!((page.status, &*page.location), (303, "/"));
    assert!(browser.is_in().await);
    assert_eq!((codes_left(&app, ada), methods(&app, ada).failed), (1, 0));
    let mut again = asked(&app).await;
    assert_eq!(give(&mut again, "recovery", RECOVERY[0]).await.status, 401);
    assert!(!again.is_in().await);
}

/// Only the code by email, which is not built yet, or an app whose secret cannot be read (DV-86).
#[tokio::test]
async fn a_recovery_code_is_the_only_way() {
    let other_key = SecretBox::new(&"6b".repeat(32)).unwrap();
    for (secret, email_only) in [
        (Some(sealer()), true),
        (None, false),
        (Some(other_key), false),
    ] {
        let (_dir, app, ada) = site(Settings {
            secret,
            mail: true,
            ..Settings::default()
        });
        turn_on(&app, ada);
        if email_only {
            write(&app, |tx| {
                two_factor::disable_totp(tx, ada)?;
                two_factor::set_email_on(tx, ada, true)
            });
        }
        let mut browser = asked(&app).await;
        for path in ["/login/2fa", "/login/2fa?m=totp", "/login/2fa?m=email"] {
            let page = browser.get(path).await;
            assert_eq!(page.status, 200, "{path}");
            assert!(page.body.contains("name=\"method\" value=\"recovery\""));
            assert!(!page.body.contains("href=\"/login/2fa"), "no other way");
        }
        for (method, code) in [
            ("totp", &*mfa::code(&RAW, step())),
            ("email", ""),
            ("recovery", ""),
        ] {
            let page = give(&mut browser, method, code).await;
            assert_eq!(page.status, 401, "{method}");
        }
        assert!(!browser.is_in().await);
        let page = give(&mut browser, "recovery", RECOVERY[0]).await;
        assert_eq!(page.status, 303);
        assert!(browser.is_in().await);
    }
}

#[tokio::test]
async fn five_wrong_codes() {
    let (dir, app, ada) = site(with_key());
    turn_on(&app, ada);
    let mut browser = asked(&app).await;
    let locked = say("security.mfa.err_locked");
    for left in [4, 3, 2, 1, 0] {
        let page = give(&mut browser, "totp", WRONG).await;
        let want = if left > 0 {
            wrong_code(left)
        } else {
            locked.clone()
        };
        assert_eq!((page.status, page.error()), (401, &*want), "{left}");
    }
    // Of the account: a new sign-in, another method and a restart do not help.
    drop(app);
    let app = open(&dir, with_key());
    let mut other = asked(&app).await;
    for (method, code) in [
        ("totp", &*mfa::code(&RAW, step())),
        ("recovery", RECOVERY[0]),
    ] {
        let page = give(&mut other, method, code).await;
        assert_eq!((page.status, page.error()), (429, &*locked));
    }
    assert!(!other.is_in().await);
    assert_eq!(codes_left(&app, ada), 2);
    write(&app, |tx| {
        let sql = "UPDATE user_2fa SET locked_until = locked_until - 300";
        Ok(tx.execute(sql, [])?)
    });
    let page = give(&mut other, "recovery", RECOVERY[0]).await;
    assert_eq!(page.status, 303);
}

#[tokio::test]
async fn ten_codes_a_minute_from_an_address() {
    let (_dir, app, ada) = site(with_key());
    turn_on(&app, ada);
    let mut browser = asked(&app).await;
    browser.ip = [192, 0, 2, 0];
    for _ in 0..10 {
        let ip = [192, 0, 2, 1].into();
        assert!(app.limits.second_step.allow(ip, Instant::now()));
    }
    let page = give(&mut browser, "recovery", RECOVERY[0]).await;
    let locked = say("security.mfa.err_locked");
    assert_eq!((page.status, page.error()), (429, &*locked));
    assert_eq!(methods(&app, ada).failed, 0, "no try of the account");
    browser.ip = [192, 0, 2, 1];
    let page = give(&mut browser, "recovery", RECOVERY[0]).await;
    assert_eq!(page.status, 303);
}

/// What happened since the password ends the step, for the page and for the form.
#[tokio::test]
async fn a_step_that_ended() {
    let (_dir, app, ada) = site(with_key());
    let first = write(&app, |tx| Ok(users::get(tx, ada)?.password_hash));
    let other = password::hash("another made-up one", [2; 16]);
    for case in ["none", "time", "password", "off", "account"] {
        turn_on(&app, ada);
        let mut browser = match case {
            "none" => Browser::new(&app),
            _ => asked(&app).await,
        };
        write(&app, |tx| {
            match case {
                "time" => {
                    let sql = "UPDATE user_sessions SET data = json_set(data, '$.second_step.at',
                                   data ->> '$.second_step.at' - 601)";
                    tx.execute(sql, [])?;
                }
                "password" => users::set_password(tx, ada, &other)?,
                "off" => two_factor::disable_totp(tx, ada)?,
                "account" => users::delete(tx, ada)?,
                _ => {}
            }
            Ok(())
        });
        let page = browser.get("/login/2fa").await;
        assert_eq!((page.status, &*page.location), (303, "/login"), "{case}");
        let page = give(&mut browser, "recovery", RECOVERY[0]).await;
        assert_eq!((page.status, &*page.location), (303, "/login"), "{case}");
        assert!(!browser.is_in().await, "{case}");
        if case != "account" {
            assert_eq!(codes_left(&app, ada), 2, "{case}");
            write(&app, |tx| users::set_password(tx, ada, &first));
        }
    }
}

/// Two requests at once: the database takes one after the other, whichever comes first.
#[tokio::test]
async fn a_code_works_once_at_the_same_time() {
    let (_dir, app, ada) = site(with_key());
    turn_on(&app, ada);
    let code = mfa::code(&RAW, step());
    for (method, code) in [("totp", &*code), ("recovery", RECOVERY[0])] {
        let (mut one, mut other) = (asked(&app).await, asked(&app).await);
        let mut copy = Browser::new(&app);
        copy.cookies = one.cookies.clone();
        copy.ip = [203, 0, 113, 0];
        let (a, b, c) = tokio::join!(
            give(&mut one, method, code),
            give(&mut other, method, code),
            give(&mut copy, method, code)
        );
        let pages = [a, b, c];
        let ok = pages.iter().filter(|p| p.location == "/").count();
        assert_eq!(ok, 1, "{method}");
        let mut inside = 0;
        for browser in [&mut one, &mut other, &mut copy] {
            inside += usize::from(browser.is_in().await);
        }
        assert_eq!(inside, 1, "{method}");
        write(&app, |tx| two_factor::reset_failures(tx, ada));
    }
}

/// Many wrong codes at once are five tries, not more.
#[tokio::test]
async fn wrong_codes_at_the_same_time() {
    let (_dir, app, ada) = site(with_key());
    turn_on(&app, ada);
    let first = asked(&app).await;
    let mut tries = tokio::task::JoinSet::new();
    for i in 0..8 {
        let (app, cookies) = (app.clone(), first.cookies.clone());
        tries.spawn(async move {
            let mut browser = Browser::new(&app);
            browser.cookies = cookies;
            browser.ip = [203, 0, 113, i];
            give(&mut browser, "totp", WRONG).await.status
        });
    }
    let mut all = tries.join_all().await;
    all.sort_unstable();
    assert_eq!(all, [401, 401, 401, 401, 401, 429, 429, 429]);
}

/// The step of one account is worth nothing for another, whoever signs in on the browser.
#[tokio::test]
async fn another_account_over_a_step() {
    let (_dir, app, ada) = site(with_key());
    turn_on(&app, ada);
    let hash = password::hash(PASSWORD, [2; 16]);
    let bea = write(&app, |tx| {
        users::create(tx, "bea@example.com", &hash, "Bea")
    });
    let mut tablet = asked(&app).await;
    let page = tablet.login("bea@example.com", PASSWORD).await;
    assert_eq!((page.status, &*page.location), (303, "/"));
    let page = give(&mut tablet, "recovery", RECOVERY[0]).await;
    assert_eq!(page.location, "/login");
    let data = "SELECT count(*) FROM user_sessions WHERE data LIKE '%second_step%'";
    let left = write(&app, |tx| {
        Ok(tx.query_row(data, [], |r| r.get::<_, i64>(0))?)
    });
    assert_eq!(left, 0, "nothing of it goes on in the session of Bea");
    let page = tablet.get("/settings/account").await;
    assert!(page.body.contains("bea@example.com"));

    // Over a session: the first account is out as soon as the second gave its password (DV-87).
    let page = tablet.login("ada@example.com", PASSWORD).await;
    assert_eq!(page.location, "/login/2fa");
    assert!(!tablet.is_in().await);
    // And a step over a step: the code goes with the last password.
    turn_on(&app, bea);
    let codes = [("salt".to_owned(), "ccccc-44444".to_owned())];
    write(&app, |tx| {
        two_factor::replace_recovery_codes(tx, bea, &codes)
    });
    tablet.login("bea@example.com", PASSWORD).await;
    assert_eq!(give(&mut tablet, "recovery", RECOVERY[0]).await.status, 401);
    let page = give(&mut tablet, "recovery", "ccccc-44444").await;
    assert_eq!(page.location, "/");
    let page = tablet.get("/settings/account").await;
    assert!(page.body.contains("bea@example.com"));
    assert_eq!(codes_left(&app, ada), 2);
}
