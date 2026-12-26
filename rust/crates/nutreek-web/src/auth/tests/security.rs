//! The settings of the second step. Every password asked again counts for the limit of its session,
//! five a minute.

use nutreek_domain::mfa;
use nutreek_domain::sealed::SecretBox;

use super::account::{hash, say, signed_in};
use super::second_step::{
    RECOVERY, WRONG, codes_left, mailed, methods, sealer, step, turn_on, with_key,
};
use super::*;
use crate::mail::tests::{broken, mails, working};

const PAGE: &str = "/settings/sicurezza";
const SCAN: &str = "/settings/security/totp";
const CONFIRM: &str = "/settings/security/totp/confirm";
const DISABLE: &str = "/settings/security/totp/disable";
const CODES: &str = "/settings/security/codes";
const RIGHT: [(&str, &str); 1] = [("password", PASSWORD)];

/// The secret on the page, for people who type it.
fn key(page: &Page) -> Vec<u8> {
    let (_, rest) = page.body.split_once("break-all").unwrap();
    let (_, rest) = rest.split_once('>').unwrap();
    mfa::decode(rest.split('<').next().unwrap()).unwrap()
}

/// The recovery codes on the page, which no cache may keep.
fn shown(page: &Page) -> Vec<String> {
    assert_eq!(page.status, 200);
    assert!(page.cache.contains(&"no-store".to_owned()));
    let codes = page.body.split("<li>").skip(1);
    let codes = codes.map(|c| c.split('<').next().unwrap().to_owned());
    let codes: Vec<_> = codes.filter(|c| c.len() == 11 && c.contains('-')).collect();
    assert_eq!(codes.len(), 10);
    codes
}

async fn confirm(browser: &mut Browser<'_>, code: &str, password: &str) -> Page {
    let form = [("code", code), ("password", password)];
    browser.post(CONFIRM, &form).await
}

fn went_back(page: &Page) {
    assert_eq!((page.status, &*page.location), (303, PAGE));
}

/// A recovery code signs in on another browser.
async fn lets_in(app: &Arc<App>, code: &str) -> bool {
    let mut browser = Browser::new(app);
    browser.login("ada@example.com", PASSWORD).await;
    let form = [("method", "recovery"), ("code", code)];
    browser.post("/login/2fa", &form).await.location == "/"
}

#[tokio::test]
async fn from_off_to_on() {
    let (_dir, app, ada) = site(with_key());
    let mut browser = Browser::new(&app);
    for path in [PAGE, SCAN, CONFIRM] {
        assert_eq!(browser.get(path).await.location, "/login", "{path}");
    }
    browser.login("ada@example.com", PASSWORD).await;
    let page = browser.get(PAGE).await;
    assert_eq!(page.status, 200);
    assert!(page.body.contains(&format!("href=\"{SCAN}\"")));
    assert!(page.body.contains(&say("security.need_mail")));
    assert!(page.body.contains(&say("security.row.codes_none")));
    assert!(!page.body.contains(DISABLE) && !page.body.contains(CODES));
    went_back(&browser.get(CONFIRM).await);
    went_back(&confirm(&mut browser, WRONG, PASSWORD).await);
    went_back(&browser.post(CODES, &RIGHT).await);

    let scan = browser.get(SCAN).await;
    assert_eq!(scan.status, 200);
    assert!(scan.cache.contains(&"no-store".to_owned()));
    assert!(
        scan.body
            .contains("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox")
    );
    let key = key(&scan);
    assert_eq!(key.len(), 20);
    assert_eq!(self::key(&browser.get(SCAN).await), key, "loaded again");
    let form = browser.get(CONFIRM).await;
    assert_eq!((form.status, form.error()), (200, ""));

    let err = say("security.totp.err_code");
    let step = step();
    let code = mfa::code(&key, step);
    for (code, password) in [(WRONG, PASSWORD), (&*code, "wrong")] {
        let page = confirm(&mut browser, code, password).await;
        assert_eq!((page.status, page.error()), (422, &*err), "{password}");
        assert!(!page.body.contains(PASSWORD) && !methods(&app, ada).is_on());
    }
    let mut phone = signed_in(&app).await;
    let mut copy = Browser::new(&app);
    copy.cookies = browser.cookies.clone();
    assert!(copy.is_in().await);
    let page = confirm(&mut browser, &code, PASSWORD).await;
    let codes = shown(&page);
    assert!(page.sets("nutreek_session").is_some());
    assert!(!copy.is_in().await, "the old cookie of this browser");
    assert!(!phone.is_in().await, "the other sessions end");
    let now = methods(&app, ada);
    assert!(now.totp_on);
    assert_eq!((now.last_step, codes_left(&app, ada)), (step, 10));
    for path in [SCAN, CONFIRM] {
        went_back(&browser.get(path).await);
    }
    went_back(&confirm(&mut browser, &code, PASSWORD).await);
    assert_eq!(codes_left(&app, ada), 10);

    let page = browser.get(PAGE).await;
    assert!(page.body.contains(DISABLE) && page.body.contains(CODES));
    let left = i18n::fill(Lang::En, "security.row.codes_left", &[("Left", "10")]);
    assert!(page.body.contains(&left));
    assert!(!page.body.contains(&codes[0]), "once");
    assert!(browser.is_in().await, "this session goes on");

    // The code that turned it on is spent.
    let mut desk = Browser::new(&app);
    desk.login("ada@example.com", PASSWORD).await;
    let form = [("method", "totp"), ("code", &*code)];
    assert_eq!(desk.post("/login/2fa", &form).await.status, 401);
    assert!(lets_in(&app, &codes[9]).await);
}

/// DV-89: each session is shown a secret of its own, and only the last one made counts.
#[tokio::test]
async fn a_secret_for_each_session() {
    let (_dir, app, ada) = site(with_key());
    let eve = write(&app, |tx| {
        users::create(
            tx,
            "eve@example.com",
            &password::hash(PASSWORD, [2; 16]),
            "Eve",
        )
    });
    let mut other = Browser::new(&app);
    other.login("eve@example.com", PASSWORD).await;
    let (mut phone, mut desk) = (signed_in(&app).await, signed_in(&app).await);
    let first = key(&phone.get(SCAN).await);
    let second = key(&desk.get(SCAN).await);
    assert_ne!(first, second);
    assert_eq!(key(&desk.get(SCAN).await), second, "loaded again");
    let step = step();
    let page = confirm(&mut phone, &mfa::code(&first, step), PASSWORD).await;
    assert_eq!(page.status, 422);
    assert!(!methods(&app, ada).totp_on);
    let third = key(&phone.get(SCAN).await);
    assert!(third != first && third != second);
    shown(&confirm(&mut phone, &mfa::code(&third, step), PASSWORD).await);
    assert!(phone.is_in().await && !desk.is_in().await);
    assert!(other.is_in().await, "that of another account goes on");
    assert!(!methods(&app, eve).is_on());

    // Turned off and on again: a new one.
    went_back(&phone.post(DISABLE, &RIGHT).await);
    assert_ne!(key(&phone.get(SCAN).await), third);
}

/// Sealed with a key the server does not have any more: the page makes another.
#[tokio::test]
async fn a_secret_that_cannot_be_read() {
    let (_dir, app, ada) = site(with_key());
    let mut browser = signed_in(&app).await;
    let old = SecretBox::new(&"6b".repeat(32)).unwrap();
    let sealed = old.seal(&mfa::secret([1; 20]), [9; 12]).unwrap();
    write(&app, |tx| {
        two_factor::set_pending_totp(tx, ada, &sealed)?;
        // Also when this session made it.
        tx.execute(
            "UPDATE user_sessions SET data = json_set(data, '$.totp', ?)",
            [&sealed],
        )?;
        Ok(())
    });
    went_back(&browser.get(CONFIRM).await);
    went_back(&confirm(&mut browser, WRONG, PASSWORD).await);
    let key = key(&browser.get(SCAN).await);
    assert_ne!(key, [1; 20]);
    let code = mfa::code(&key, step());
    shown(&confirm(&mut browser, &code, PASSWORD).await);
}

/// The limit of the address, which the sign-in shares.
#[tokio::test]
async fn too_many_codes_from_an_address() {
    let (_dir, app, ada) = site(with_key());
    let mut browser = signed_in(&app).await;
    let code = mfa::code(&key(&browser.get(SCAN).await), step());
    for _ in 0..10 {
        let ip = [192, 0, 2, 1].into();
        assert!(app.limits.second_step.allow(ip, Instant::now()));
    }
    browser.ip = [192, 0, 2, 0];
    let page = confirm(&mut browser, &code, PASSWORD).await;
    let err = say("security.totp.err_code");
    assert_eq!((page.status, page.error()), (422, &*err));
    assert!(!methods(&app, ada).totp_on);
    shown(&confirm(&mut browser, &code, PASSWORD).await);
}

const EMAIL: &str = "/settings/security/email";
const START: &str = "/settings/security/email/start";
const CONFIRM_EMAIL: &str = "/settings/security/email/confirm";
const DISABLE_EMAIL: &str = "/settings/security/email/disable";

#[tokio::test]
async fn the_code_by_email() {
    let (mailer, log) = working().await;
    let (_dir, app, ada) = site(Settings {
        mail: Some(mailer),
        ..with_key()
    });
    let mut browser = signed_in(&app).await;
    let page = browser.get(PAGE).await;
    assert!(page.body.contains(&say("security.row.email_desc")));
    assert!(!page.body.contains(&say("security.need_mail")));
    assert!(page.body.contains(&format!("action=\"{START}\"")));
    assert!(!page.body.contains(DISABLE_EMAIL));

    // Twice within a minute is one mail.
    for _ in 0..2 {
        let page = browser.post(START, &[]).await;
        assert_eq!((page.status, &*page.location), (303, EMAIL));
    }
    assert_eq!(mails(&log).len(), 1);
    let page = browser.get(EMAIL).await;
    assert_eq!((page.status, page.error()), (200, ""));
    assert!(page.body.contains("ada@example.com"));
    let code = mailed(&log);
    let err = say("security.totp.err_code");
    for (code, password) in [(WRONG, PASSWORD), (&*code, "wrong")] {
        let form = [("code", code), ("password", password)];
        let page = browser.post(CONFIRM_EMAIL, &form).await;
        assert_eq!((page.status, page.error()), (422, &*err), "{password}");
        assert!(!methods(&app, ada).is_on());
    }
    let form = [("code", &*code), ("password", PASSWORD)];
    let mut phone = signed_in(&app).await;
    let mut copy = Browser::new(&app);
    copy.cookies = browser.cookies.clone();
    assert!(copy.is_in().await);
    let page = browser.post(CONFIRM_EMAIL, &form).await;
    let codes = shown(&page);
    assert!(page.sets("nutreek_session").is_some());
    assert!(!copy.is_in().await, "the old cookie of this browser");
    assert!(!phone.is_in().await, "the other sessions end (DV-115)");
    assert!(browser.is_in().await, "this session goes on");
    let now = methods(&app, ada);
    assert!(
        now.email_on && now.email_code_hash.is_empty(),
        "it is spent"
    );
    assert_eq!(codes_left(&app, ada), 10);

    // Already on: no other mail, and the code is worth nothing now.
    assert_eq!(browser.post(START, &[]).await.location, EMAIL);
    assert_eq!(mails(&log).len(), 1);
    assert_eq!(browser.post(CONFIRM_EMAIL, &form).await.status, 422);

    went_back(&browser.post(DISABLE_EMAIL, &[("password", "wrong")]).await);
    let page = browser.get(PAGE).await;
    assert!(page.body.contains(&say("security.flash.err_password")));
    assert!(page.body.contains(DISABLE_EMAIL));
    assert!(methods(&app, ada).email_on);
    assert!(lets_in(&app, &codes[0]).await);
    let mut other = Browser::new(&app);
    other.login("ada@example.com", PASSWORD).await;
    let form = [("method", "email"), ("code", &*mailed(&log))];
    assert_eq!(other.post("/login/2fa", &form).await.location, "/");
    went_back(&other.post(DISABLE_EMAIL, &RIGHT).await);
    assert!(!methods(&app, ada).is_on());
    assert_eq!(codes_left(&app, ada), 0, "they go with the last method");
}

/// DV-116: turning the email off and on does not send mails one after the other to an address that
/// somebody else may have registered.
#[tokio::test]
async fn turning_the_email_off_does_not_hurry_the_next_mail() {
    let (mailer, log) = working().await;
    let (_dir, app, _) = site(Settings {
        mail: Some(mailer),
        ..with_key()
    });
    let mut browser = signed_in(&app).await;
    assert_eq!(browser.post(START, &[]).await.location, EMAIL);
    for _ in 0..3 {
        went_back(&browser.post(DISABLE_EMAIL, &RIGHT).await);
        let page = browser.post(START, &[]).await;
        assert_eq!(page.location, "/settings/security/email?sent=0");
        assert_eq!(mails(&log).len(), 1);
    }
    write(&app, |tx| {
        let sql = "UPDATE user_2fa SET email_code_sent = email_code_sent - 60";
        Ok(tx.execute(sql, [])?)
    });
    assert_eq!(browser.post(START, &[]).await.location, EMAIL);
    assert_eq!(mails(&log).len(), 2);
}

/// DV-110: nobody is told of a mail that did not go.
#[tokio::test]
async fn a_code_by_email_that_failed() {
    let (_dir, app, _) = site(Settings {
        mail: Some(broken()),
        ..with_key()
    });
    let mut browser = signed_in(&app).await;
    let failed = "/settings/security/email?sent=0";
    assert_eq!(browser.post(START, &[]).await.location, failed);
    let page = browser.get(failed).await;
    assert_eq!(page.error(), say("security.mfa.not_sent"));
    assert!(!page.body.contains("ada@example.com"), "nobody wrote there");

    // Too many: nothing goes either.
    for _ in 0..10 {
        let ip = [192, 0, 2, 1].into();
        assert!(app.limits.second_step.allow(ip, Instant::now()));
    }
    browser.ip = [192, 0, 2, 0];
    assert_eq!(browser.post(START, &[]).await.location, failed);
}

#[tokio::test]
async fn without_a_mail_server() {
    let (_dir, app, ada) = site(with_key());
    let mut browser = signed_in(&app).await;
    went_back(&browser.get(EMAIL).await);
    for path in [START, CONFIRM_EMAIL] {
        went_back(&browser.post(path, &RIGHT).await);
    }
    // What is on can still be turned off.
    write(&app, |tx| two_factor::set_email_on(tx, ada, true));
    went_back(&browser.post(DISABLE_EMAIL, &RIGHT).await);
    assert!(!methods(&app, ada).is_on());
}

/// The codes of a method that was on before stay, and are not shown again.
#[tokio::test]
async fn a_second_method() {
    let (_dir, app, ada) = site(with_key());
    turn_on(&app, ada);
    write(&app, |tx| {
        two_factor::disable_totp(tx, ada)?;
        two_factor::set_email_on(tx, ada, true)
    });
    let step = step();
    let mut browser = Browser::new(&app);
    browser.login("ada@example.com", PASSWORD).await;
    let form = [("method", "recovery"), ("code", RECOVERY[0])];
    browser.post("/login/2fa", &form).await;
    let page = browser.get(PAGE).await;
    assert!(page.body.contains(&say("security.row.email_desc")));
    assert!(page.body.contains(DISABLE_EMAIL));
    let key = key(&browser.get(SCAN).await);
    let mut copy = Browser::new(&app);
    copy.cookies = browser.cookies.clone();
    went_back(&confirm(&mut browser, &mfa::code(&key, step), PASSWORD).await);
    assert!(!copy.is_in().await, "the old cookie of this browser");
    let page = browser.get(PAGE).await;
    assert!(page.body.contains(&say("security.flash.on")));
    assert_eq!(codes_left(&app, ada), 1);

    // They stay too while the email is on.
    went_back(&browser.post(DISABLE, &RIGHT).await);
    assert!(methods(&app, ada).is_on());
    assert_eq!(codes_left(&app, ada), 1);
}

#[tokio::test]
async fn off_and_new_codes_need_the_password() {
    let (_dir, app, ada) = site(with_key());
    let mut browser = signed_in(&app).await;
    turn_on(&app, ada);
    for path in [DISABLE, CODES] {
        went_back(&browser.post(path, &[("password", "wrong")]).await);
        let page = browser.get(PAGE).await;
        assert!(page.body.contains(&say("security.flash.err_password")));
        assert!(methods(&app, ada).totp_on);
        assert_eq!(codes_left(&app, ada), 2);
    }
    let codes = shown(&browser.post(CODES, &RIGHT).await);
    assert!(!lets_in(&app, RECOVERY[0]).await, "the old ones are void");
    assert!(lets_in(&app, &codes[0]).await);

    went_back(&browser.post(DISABLE, &RIGHT).await);
    let page = browser.get(PAGE).await;
    assert!(page.body.contains(&say("security.flash.off")));
    let now = methods(&app, ada);
    assert!(!now.is_on() && now.totp_secret.is_empty());
    assert_eq!(codes_left(&app, ada), 0);
    signed_in(&app).await; // with the password alone
}

/// The sixth password of a minute, also a right one, turns nothing off and on.
#[tokio::test]
async fn too_many_passwords() {
    let (_dir, app, ada) = site(with_key());
    let mut browser = signed_in(&app).await;
    let key = key(&browser.get(SCAN).await);
    let code = mfa::code(&key, step());
    for _ in 0..5 {
        assert_eq!(confirm(&mut browser, &code, "wrong").await.status, 422);
    }
    let runs = app.passwords.runs.load(Relaxed);
    assert_eq!(confirm(&mut browser, &code, PASSWORD).await.status, 422);
    assert!(!methods(&app, ada).totp_on);
    turn_on(&app, ada);
    for path in [DISABLE, CODES] {
        went_back(&browser.post(path, &RIGHT).await);
    }
    assert!(methods(&app, ada).totp_on);
    assert_eq!(codes_left(&app, ada), 2);
    assert_eq!(app.passwords.runs.load(Relaxed), runs);
}

#[tokio::test]
async fn without_the_key() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let page = browser.get(PAGE).await;
    assert!(page.body.contains(&say("security.need_key")));
    assert!(!page.body.contains(&format!("href=\"{SCAN}\"")));
    // Made with a key that is gone (DV-88).
    let sealed = sealer().seal("GEZDGNBV", [9; 12]).unwrap();
    write(&app, |tx| two_factor::set_pending_totp(tx, ada, &sealed));
    for path in [SCAN, CONFIRM] {
        went_back(&browser.get(path).await);
    }
    went_back(&confirm(&mut browser, WRONG, PASSWORD).await);
    // It can still be turned off, and give new codes.
    turn_on(&app, ada);
    shown(&browser.post(CODES, &RIGHT).await);
    went_back(&browser.post(DISABLE, &RIGHT).await);
    assert!(!methods(&app, ada).is_on());
}

/// While the password is checked another request ends the session or changes the password, makes
/// another secret or turns the app off.
#[tokio::test]
async fn something_changes_meanwhile() {
    let (_dir, app, ada) = site(with_key());
    let first = hash(&app, ada);
    let other = password::hash("another made-up one", [2; 16]);
    for (i, path) in (0..).zip([CONFIRM, DISABLE, CODES]) {
        for change in ["session", "password", "method"] {
            if (path, change) == (DISABLE, "method") {
                continue; // turned off twice is turned off
            }
            write(&app, |tx| {
                two_factor::disable_totp(tx, ada)?;
                users::set_password(tx, ada, &first)
            });
            let mut browser = Browser::new(&app);
            browser.ip = [203, 0, 113 + i, 0]; // five sign-ins a minute from one address
            browser.login("ada@example.com", PASSWORD).await;
            let code = match path {
                CONFIRM => mfa::code(&key(&browser.get(SCAN).await), step()),
                _ => {
                    turn_on(&app, ada);
                    String::new()
                }
            };
            let form = [("code", &*code), ("password", PASSWORD)];
            let turns = all_turns(&app).await;
            // The request runs until it waits for its turn, then the other one.
            let mut request = std::pin::pin!(browser.post(path, &form));
            let asked = app.passwords.asked.load(Relaxed);
            while app.passwords.asked.load(Relaxed) == asked {
                let wait = Duration::from_millis(5);
                assert!(timeout(wait, &mut request).await.is_err(), "it waits");
            }
            write(&app, |tx| match change {
                "session" => Ok(tx.execute("DELETE FROM user_sessions", []).map(drop)?),
                "password" => users::set_password(tx, ada, &other),
                _ if path == CONFIRM => two_factor::set_pending_totp(tx, ada, "another"),
                _ => two_factor::disable_totp(tx, ada),
            });
            drop(turns);
            let page = request.await;
            let case = format!("{path}, {change}");
            let to = if change == "method" { PAGE } else { "/login" };
            assert_eq!((page.status, &*page.location), (303, to), "{case}");
            let on = path != CONFIRM && change != "method";
            assert_eq!(methods(&app, ada).totp_on, on, "{case}");
        }
    }
}
