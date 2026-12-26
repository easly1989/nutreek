//! The code after the password. The secrets and the codes are made up.

use nutreek_domain::mfa;
use nutreek_domain::sealed::SecretBox;

use super::account::say;
use super::recovery::{refuse, wait_over};
use super::*;
use crate::mail::tests::{Log, broken, mails, working};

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
    assert!(!form.body.contains("/login/2fa/email"), "it is off");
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

/// Only the code by email, when the mail server is gone (DV-111), or an app whose secret cannot be read
/// (DV-86).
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
        let page = browser.post("/login/2fa/email", &[]).await;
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

/// Turns the code by email on, beside the app when that is on.
fn email_on(app: &App, user: UserId) {
    write(app, |tx| two_factor::set_email_on(tx, user, true));
}

/// The code of the last mail.
pub(super) fn mailed(log: &Log) -> String {
    let text = mails(log).pop().expect("a mail").text;
    let code = text
        .split_whitespace()
        .find(|w| w.len() == 6 && w.parse::<u32>().is_ok());
    code.expect("a code").to_owned()
}

async fn with_mail() -> (Settings, Log) {
    let (mailer, log) = working().await;
    let settings = Settings {
        mail: Some(mailer),
        ..with_key()
    };
    (settings, log)
}

#[tokio::test]
async fn a_code_by_email() {
    let (settings, log) = with_mail().await;
    let (_dir, app, ada) = site(settings);
    email_on(&app, ada);
    let mut browser = Browser::new(&app);
    let page = browser.login("ada@example.com", PASSWORD).await;
    assert_eq!((page.status, &*page.location), (303, "/login/2fa?m=email"));
    assert!(page.sets("nutreek_device").is_none(), "nobody is in yet");
    let sent = mails(&log);
    let code = mailed(&log);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "ada@example.com");
    // The account has no language: English, whatever the browser asks for.
    assert_eq!(sent[0].subject, say("mail.code.subject"));
    let want = format!(
        "Hi Ada,\n\n{} {code}\n\n{}\n",
        i18n::t(Lang::En, "mail.code.intro"),
        i18n::t(Lang::En, "mail.code.expiry")
    );
    assert_eq!(sent[0].text, want);
    assert!(sent[0].html.contains(&format!(">{code}</p>")));
    let stored = methods(&app, ada);
    assert_ne!(stored.email_code_hash, code);
    assert_eq!(stored.email_code_salt.len(), 24);
    assert_eq!(stored.email_code_expires - stored.email_code_sent, 600);

    for path in ["/login/2fa", "/login/2fa?m=email", "/login/2fa?m=totp"] {
        let page = browser.get(path).await;
        assert!(
            page.body.contains("name=\"method\" value=\"email\""),
            "{path}"
        );
        assert!(page.body.contains("a***@example.com"));
        assert!(!page.body.contains("ada@example.com"));
        assert!(page.body.contains("action=\"/login/2fa/email\""));
        assert!(!page.body.contains("/login/2fa?m=totp"), "there is no app");
    }
    let page = give(&mut browser, "email", WRONG).await;
    assert_eq!((page.status, page.error()), (401, &*wrong_code(4)));
    let typed = format!(" {} {} ", &code[..3], &code[3..]);
    let page = give(&mut browser, "email", &typed).await;
    assert_eq!((page.status, &*page.location), (303, "/"));
    assert!(page.sets("nutreek_device").is_some());
    assert!(browser.is_in().await);

    // Once. Within a minute the next sign-in has no other code: that one is spent, so it gets one.
    let mut desk = Browser::new(&app);
    desk.login("ada@example.com", PASSWORD).await;
    assert_eq!(mails(&log).len(), 2);
    assert_eq!(give(&mut desk, "email", &code).await.status, 401);
    // After ten minutes it is worth nothing.
    let code = mailed(&log);
    write(&app, |tx| {
        let sql = "UPDATE user_2fa SET email_code_expires = email_code_expires - 600";
        Ok(tx.execute(sql, [])?)
    });
    assert_eq!(give(&mut desk, "email", &code).await.status, 401);
    assert!(!desk.is_in().await);
}

/// With the app on, a code goes only to who asks, and not again within a minute.
#[tokio::test]
async fn another_code_by_email() {
    let (settings, log) = with_mail().await;
    let (_dir, app, ada) = site(settings);
    turn_on(&app, ada);
    email_on(&app, ada);
    write(&app, |tx| users::set_locale(tx, ada, "it"));
    let mut browser = asked(&app).await;
    assert!(mails(&log).is_empty());
    let page = browser.get("/login/2fa?m=recovery").await;
    assert!(page.body.contains("action=\"/login/2fa/email\""));
    let again = async |browser: &mut Browser<'_>| {
        let page = browser.post("/login/2fa/email", &[]).await;
        assert_eq!(page.status, 303);
        page.location
    };
    const SENT: &str = "/login/2fa?m=email&sent=1";
    for _ in 0..2 {
        assert_eq!(again(&mut browser).await, SENT);
        assert_eq!(mails(&log).len(), 1);
    }
    assert_eq!(
        mails(&log)[0].subject,
        i18n::t(Lang::It, "mail.code.subject")
    );
    let page = browser.get(SENT).await;
    assert!(page.body.contains(&say("security.mfa.sent")));
    assert!(page.body.contains("href=\"/login/2fa?m=totp\""));
    let first = mailed(&log);
    write(&app, |tx| {
        let sql = "UPDATE user_2fa SET email_code_sent = email_code_sent - 60";
        Ok(tx.execute(sql, [])?)
    });
    again(&mut browser).await;
    assert_eq!(mails(&log).len(), 2);
    let second = mailed(&log);
    if first != second {
        assert_eq!(give(&mut browser, "email", &first).await.status, 401);
    }
    // One of the email is none of the app.
    assert_eq!(give(&mut browser, "totp", &second).await.status, 401);
    assert_eq!(give(&mut browser, "email", &second).await.status, 303);

    // Nobody waits, or the email is off: nothing goes out.
    assert_eq!(again(&mut browser).await, "/login");
    write(&app, |tx| two_factor::set_email_on(tx, ada, false));
    let mut other = asked(&app).await;
    assert_eq!(again(&mut other).await, "/login/2fa");
    email_on(&app, ada);
    other.ip = [192, 0, 2, 0];
    for _ in 0..10 {
        let ip = [192, 0, 2, 1].into();
        assert!(app.limits.second_step.allow(ip, Instant::now()));
    }
    assert_eq!(again(&mut other).await, "/login/2fa", "too many");
    assert_eq!(mails(&log).len(), 2);
}

/// DV-111: the code by email is the way that works.
#[tokio::test]
async fn an_app_that_cannot_be_read_beside_the_email() {
    let (mailer, log) = working().await;
    let (_dir, app, ada) = site(Settings {
        mail: Some(mailer),
        ..Settings::default() // no key
    });
    turn_on(&app, ada);
    email_on(&app, ada);
    let mut browser = Browser::new(&app);
    let page = browser.login("ada@example.com", PASSWORD).await;
    assert_eq!(page.location, "/login/2fa?m=email");
    let page = browser.get("/login/2fa?m=totp").await;
    assert!(!page.body.contains("/login/2fa?m=totp"));
    let page = give(&mut browser, "email", &mailed(&log)).await;
    assert_eq!((page.status, &*page.location), (303, "/"));
}

/// DV-110 and DV-112: the page says that no mail went, and the next one does not have to wait.
#[tokio::test]
async fn a_code_that_was_not_mailed() {
    for mailer in [broken(), working().await.0] {
        let (_dir, app, ada) = site(Settings {
            mail: Some(mailer),
            ..Settings::default()
        });
        refuse(&app, ada);
        email_on(&app, ada);
        let codes = [("salt".to_owned(), RECOVERY[0].to_owned())];
        write(&app, |tx| {
            two_factor::replace_recovery_codes(tx, ada, &codes)
        });
        let mut browser = Browser::new(&app);
        let failed = "/login/2fa?m=email&sent=0";
        let page = browser.login("refused@example.com", PASSWORD).await;
        assert_eq!((page.status, &*page.location), (303, failed));
        let first = methods(&app, ada);
        assert_eq!(first.email_code_sent, 0);
        let page = browser.get(failed).await;
        assert_eq!(page.error(), say("security.mfa.not_sent"));
        assert!(
            !page.body.contains("r***@example.com"),
            "nobody wrote there"
        );
        assert_eq!(browser.post("/login/2fa/email", &[]).await.location, failed);
        let second = methods(&app, ada);
        assert_ne!(
            first.email_code_salt, second.email_code_salt,
            "it tried again"
        );
        // The other way in goes on.
        assert_eq!(
            give(&mut browser, "recovery", RECOVERY[0]).await.status,
            303
        );
    }
}

/// The request does not wait for a silent mail server for ever.
#[tokio::test]
async fn a_mail_server_that_says_nothing() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mailer = crate::mail::tests::at(listener.local_addr().unwrap().port());
    let (_dir, app, ada) = site(Settings {
        mail: Some(mailer.clone()),
        ..Settings::default()
    });
    email_on(&app, ada);
    let mut browser = Browser::new(&app);
    let start = tokio::time::Instant::now();
    let page = browser.login("ada@example.com", PASSWORD);
    let silent = async {
        let _open = listener.accept().await.unwrap();
        wait_over().await;
        std::future::pending::<()>().await
    };
    let page = tokio::select! { page = page => page, () = silent => unreachable!() };
    assert_eq!(page.location, "/login/2fa?m=email&sent=0");
    assert!((25..40).contains(&start.elapsed().as_secs()));
    assert!(mailer.is_down(), "for the message of DV-107");
}

/// Who leaves while the code is being mailed finds no code that never went.
#[tokio::test]
async fn a_client_that_leaves_during_the_mail() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mailer = crate::mail::tests::at(listener.local_addr().unwrap().port());
    let (_dir, app, ada) = site(Settings {
        mail: Some(mailer.clone()),
        ..Settings::default()
    });
    email_on(&app, ada);
    let mut browser = Browser::new(&app);
    let _open = tokio::select! {
        _ = browser.login("ada@example.com", PASSWORD) => unreachable!(),
        open = listener.accept() => open.unwrap(),
    };
    assert_ne!(methods(&app, ada).email_code_sent, 0);
    wait_over().await;
    let undone = async {
        while methods(&app, ada).email_code_sent != 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    timeout(Duration::from_secs(300), undone).await.unwrap();
    assert!(mailer.is_down());
}
