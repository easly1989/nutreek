//! The link by mail to choose a new password.

use nutreek_store::{api_tokens, identities, password_resets};

use super::account::{hash, say, signed_in};
use super::second_step::{methods, turn_on, with_key};
use super::*;
use crate::auth::recovery::mail_link;
use crate::mail::tests::{Log, broken, mails, working};

const NEW: &str = "another made-up one";
const BASE: &str = "https://nutreek.example.com/app";

async fn with_mail() -> (Settings, Log) {
    let (mailer, log) = working().await;
    let settings = Settings {
        mail: Some(mailer),
        base_url: BASE.into(),
        ..with_key()
    };
    (settings, log)
}

/// The work after the answers is over.
async fn settled(app: &App) {
    drop(app.mails.acquire_many(8).await.unwrap());
}

async fn forgot(browser: &mut Browser<'_>, email: &str) {
    let page = browser.post("/forgot", &[("email", email)]).await;
    assert_eq!((page.status, &*page.location), (303, "/forgot/sent"));
    settled(browser.app).await;
}

/// The same work when the limit of the email, one a minute, is over.
async fn forgot_later(app: &App) {
    mail_link(app, "ada@example.com".into(), Lang::En).await;
}

/// The path of the link in the last mail.
fn link(log: &Log) -> String {
    let text = mails(log).pop().expect("a mail").text;
    let line = text.lines().find_map(|l| l.strip_prefix(BASE));
    line.expect("a link").to_owned()
}

/// Asks for a link and opens it.
async fn opened<'a>(app: &'a Arc<App>, log: &Log) -> Browser<'a> {
    let mut browser = Browser::new(app);
    forgot(&mut browser, "ada@example.com").await;
    let page = browser.get(&link(log)).await;
    assert_eq!((page.status, &*page.location), (303, "/reset"));
    browser
}

/// What names the link in the form of `/reset`.
async fn mark(browser: &mut Browser<'_>) -> String {
    let page = browser.get("/reset").await;
    let (_, rest) = page.body.split_once("name=\"link\" value=\"").unwrap();
    rest.split('"').next().unwrap().to_owned()
}

/// Loads the form and sends it.
async fn choose(browser: &mut Browser<'_>, password: &str) -> Page {
    let link = mark(browser).await;
    let form = [("password", password), ("link", &*link)];
    browser.post("/reset", &form).await
}

/// The account of Eve, with the same password.
fn eve(app: &App) {
    let hash = password::hash(PASSWORD, [2; 16]);
    write(app, |tx| users::create(tx, "eve@example.com", &hash, "Eve"));
}

fn count(app: &App, table: &str) -> i64 {
    let sql = format!("SELECT count(*) FROM {table}");
    write(app, |tx| Ok(tx.query_row(&sql, [], |r| r.get(0))?))
}

/// The mail server of the tests refuses the address of the account from now on.
pub(super) fn refuse(app: &App, user: UserId) {
    write(app, |tx| {
        let sql = "UPDATE users SET email = 'refused@example.com' WHERE id = ?";
        Ok(tx.execute(sql, [user.get()])?)
    });
}

/// The clock runs by itself from now on.
pub(super) async fn wait_over() {
    tokio::time::pause();
}

#[tokio::test]
async fn a_new_password() {
    let (settings, log) = with_mail().await;
    let (_dir, app, ada) = site(settings);
    let mut browser = Browser::new(&app);
    assert!(
        browser
            .get("/login")
            .await
            .body
            .contains("href=\"/forgot\"")
    );
    assert_eq!(browser.get("/forgot").await.status, 200);
    forgot(&mut browser, " ADA@example.com ").await;
    let page = browser.get("/forgot/sent").await;
    assert_eq!((page.status, page.error()), (200, ""));
    let sent = mails(&log);
    assert_eq!((sent.len(), &*sent[0].to), (1, "ada@example.com"));
    assert_eq!(sent[0].subject, say("mail.reset.subject"));
    let path = link(&log);
    let want = format!(
        "Hi Ada,\n\n{}\n\n{BASE}{path}\n\n{}\n",
        i18n::t(Lang::En, "mail.reset.intro"),
        i18n::t(Lang::En, "mail.reset.expiry")
    );
    assert_eq!(sent[0].text, want);
    assert!(sent[0].html.contains(&format!("href=\"{BASE}{path}\"")));
    let token = path.strip_prefix("/reset/").unwrap().to_owned();
    assert_eq!(token.len(), 43);
    let stored = write(&app, |tx| {
        let sql = "SELECT token_hash, expires_at - unixepoch() FROM password_resets";
        Ok(tx.query_row(sql, [], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?)
    });
    assert_ne!(stored.0, token);
    assert!((3590..=3600).contains(&stored.1));

    // DV-71: the address of the page does not have the token, nor does the page.
    let page = browser.get(&path).await;
    assert_eq!((page.status, &*page.location), (303, "/reset"));
    let cookie = page.sets("nutreek_session").unwrap();
    assert!(cookie.contains("Max-Age=600;"), "{cookie}");
    assert_eq!(browser.get(&path).await.location, "/reset", "again");
    let page = browser.get("/reset").await;
    assert_eq!((page.status, page.error()), (200, ""));
    assert!(page.body.contains("action=\"/reset\""));
    assert!(!page.body.contains(&token));
    assert!(!page.body.contains(&stored.0), "nor what is kept of it");
    assert_eq!(browser.get("/reset").await.status, 200, "loaded again");
    let long = "è".repeat(37);
    for (given, want) in [("1234567", "password_short"), (&*long, "password_long")] {
        let page = choose(&mut browser, given).await;
        assert_eq!((page.status, page.error()), (422, &*error(want)));
        assert!(page.body.contains("action=\"/reset\""));
    }
    let page = choose(&mut browser, NEW).await;
    assert_eq!((page.status, &*page.location), (303, "/login"));
    assert!(page.sets("nutreek_device").is_some(), "who has the mailbox");
    let page = browser.get("/login").await;
    assert_eq!(page.status, 200, "no sign-in by itself");
    assert!(page.body.contains(&say("auth.flash.password_reset")));

    // The browser is a known one: wrong passwords of others do not keep it out.
    lock_with(&app, "ada@example.com", NEW).await;
    assert_eq!(browser.login("ada@example.com", PASSWORD).await.status, 401);
    assert_eq!(browser.login("ada@example.com", NEW).await.location, "/");

    // Once.
    let mut other = Browser::new(&app);
    let page = other.get(&path).await;
    assert_eq!(page.status, 410);
    assert!(page.body.contains(&say("auth.reset.expired_title")));
    assert_eq!(count(&app, "password_resets"), 0);
    assert!(hash(&app, ada).starts_with("$2a$12$"));
}

/// Without a provider too (DV-18), and in one transaction (DV-109).
#[tokio::test]
async fn everything_ends_with_the_old_password() {
    let (settings, log) = with_mail().await;
    let (_dir, app, ada) = site(settings);
    let hash = password::hash(PASSWORD, [2; 16]);
    let bea = write(&app, |tx| {
        users::create(tx, "bea@example.com", &hash, "Bea")
    });
    let mut phone = signed_in(&app).await;
    for user in [ada, bea] {
        turn_on(&app, user);
        write(&app, |tx| {
            api_tokens::create(tx, user, "x", [user.get() as u8; 32])?;
            identities::link(tx, user, "https://id.example", &user.get().to_string())?;
            let sql = "INSERT INTO passkeys (user_id, user_handle, credential_id, name,
                           credential, created_at) VALUES (?1, x'00', 'id' || ?1, 'x', '{}', 0)";
            Ok(tx.execute(sql, [user.get()])?)
        });
    }
    // Somebody else is signed in on the browser that opens the link.
    let mut tablet = Browser::new(&app);
    tablet.login("bea@example.com", PASSWORD).await;
    let form = [("method", "recovery"), ("code", "aaaaa-22222")];
    tablet.post("/login/2fa", &form).await;
    assert!(tablet.is_in().await);
    forgot(&mut Browser::new(&app), "ada@example.com").await;
    let path = link(&log);
    assert_eq!(tablet.get(&path).await.location, "/reset");
    assert!(tablet.is_in().await, "until the new password");
    let page = tablet.get("/reset").await;
    assert_eq!(page.status, 200);
    assert!(page.body.contains("id=\"sidebar\""), "their layout");

    // Half of it is nothing.
    let trigger =
        "CREATE TRIGGER no BEFORE DELETE ON passkeys BEGIN SELECT raise(ABORT, 'no'); END";
    write(&app, |tx| Ok(tx.execute_batch(trigger)?));
    let page = choose(&mut tablet, NEW).await;
    assert_eq!(page.status, 500);
    assert!(phone.is_in().await && tablet.is_in().await);
    assert_eq!(count(&app, "password_resets"), 1);
    write(&app, |tx| Ok(tx.execute_batch("DROP TRIGGER no")?));

    let page = choose(&mut tablet, NEW).await;
    assert_eq!((page.status, &*page.location), (303, "/login"));
    assert!(!phone.is_in().await && !tablet.is_in().await);
    assert!(!methods(&app, ada).is_on() && methods(&app, bea).is_on());
    for table in ["api_tokens", "user_identities", "passkeys"] {
        let of = format!("{table} WHERE user_id = {}", ada.get());
        assert_eq!(count(&app, &of), 0, "{table}");
        assert_eq!(count(&app, table), 1, "those of Bea stay: {table}");
    }
    let page = phone.login("ada@example.com", NEW).await;
    assert_eq!(page.location, "/", "no code is asked for");
}

/// Whoever tries addresses at random fills no table, and learns nothing.
#[tokio::test]
async fn links_that_do_not_work() {
    let (settings, log) = with_mail().await;
    let (_dir, app, _) = site(settings.clone());
    let mut browser = Browser::new(&app);
    let made_up = format!("/reset/{}", "A".repeat(43));
    for path in [&*made_up, "/reset/x", "/reset/%ff", "/reset"] {
        let page = browser.get(path).await;
        assert_eq!(page.status, 410, "{path}");
        assert!(page.sets("nutreek_session").is_none(), "{path}");
        let page = browser.post(path, &[("password", NEW)]).await;
        assert_eq!(page.status, 410, "{path}");
    }
    assert_eq!(count(&app, "user_sessions"), 0);
    assert_eq!(app.passwords.runs.load(Relaxed), 0, "no work for nothing");

    // Its hour passes, or the password is changed in the settings (DV-83), with the page open.
    for change in ["time", "password"] {
        let (_dir, app, ada) = site(settings.clone());
        let mut browser = opened(&app, &log).await;
        let link_of_form = mark(&mut browser).await;
        if change == "time" {
            write(&app, |tx| {
                let sql = "UPDATE password_resets SET expires_at = unixepoch()";
                Ok(tx.execute(sql, [])?)
            });
        } else {
            let form = [
                ("current_password", PASSWORD),
                ("new_password", NEW),
                ("confirm_password", NEW),
            ];
            let page = signed_in(&app)
                .await
                .post("/settings/password", &form)
                .await;
            assert_eq!(page.location, "/settings/account?ok=password");
            assert_eq!(count(&app, "password_resets"), 0);
        }
        let before = hash(&app, ada);
        for path in ["/reset", &link(&log)] {
            assert_eq!(browser.get(path).await.status, 410, "{change} {path}");
        }
        let page = browser
            .post(
                "/reset",
                &[("password", "a third one"), ("link", &link_of_form)],
            )
            .await;
        assert_eq!(page.status, 410, "{change}");
        assert_eq!(hash(&app, ada), before, "{change}");
    }
}

/// A page that Go showed before the change of server.
#[tokio::test]
async fn a_form_with_the_link_in_its_address() {
    let (settings, log) = with_mail().await;
    let (_dir, app, _) = site(settings);
    let mut browser = Browser::new(&app);
    forgot(&mut browser, "ada@example.com").await;
    let path = link(&log);
    let page = browser.post(&path, &[("password", "short")]).await;
    assert_eq!(page.status, 422);
    assert!(page.body.contains(&format!("action=\"{path}\"")));
    let page = browser.post(&path, &[("password", NEW)]).await;
    assert_eq!((page.status, &*page.location), (303, "/login"));
    assert_eq!(browser.login("ada@example.com", NEW).await.location, "/");
}

/// What the mail server hears, without the mail itself.
fn heard(log: &Log) -> String {
    std::mem::take(&mut *log.lock().unwrap())
}

/// The server is asked the same for every email; only a link that is due goes on from there.
#[tokio::test]
async fn one_link_and_the_same_work_for_everybody() {
    let (settings, log) = with_mail().await;
    let (_dir, app, _) = site(settings);
    let mut browser = Browser::new(&app);
    let page = browser.post("/language", &[("lang", "it")]).await;
    assert_eq!(page.status, 303);
    forgot(&mut browser, "ada@example.com").await;
    assert_eq!(
        mails(&log)[0].subject,
        i18n::t(Lang::It, "mail.reset.subject"),
        "of the request: the account has none"
    );
    let old = link(&log);
    let due = heard(&log);
    let (before, _) = due.split_once("MAIL FROM").unwrap();
    let before = format!("{before}QUIT\r\n");

    // The second one within a minute does nothing at all.
    forgot(&mut browser, "Ada@example.com").await;
    assert_eq!(heard(&log), "");
    forgot(&mut browser, "nobody@example.com").await;
    assert_eq!(heard(&log), before);
    forgot_later(&app).await;
    assert_eq!(heard(&log), before, "a link went a moment ago");
    assert_eq!(browser.get(&old).await.location, "/reset", "it still works");

    write(&app, |tx| {
        let sql = "UPDATE password_resets SET expires_at = expires_at - 900";
        Ok(tx.execute(sql, [])?)
    });
    forgot_later(&app).await;
    let new = link(&log);
    assert_eq!(browser.get(&old).await.status, 410, "one for each account");
    assert_eq!(browser.get(&new).await.location, "/reset");
}

/// Without what is new in each page.
fn plain(page: &Page) -> (u16, String) {
    let body = page.body.replace(page.token(), "token");
    (page.status, body)
}

/// DV-107: the message is there for everybody or for nobody.
#[tokio::test]
async fn when_mail_does_not_work() {
    let down = say("auth.forgot.mail_down");
    let mut seen = Vec::new();
    for email in ["ada@example.com", "nobody@example.com"] {
        let (_dir, app, _) = site(Settings {
            mail: Some(broken()),
            ..Settings::default()
        });
        let mut browser = Browser::new(&app);
        for path in ["/forgot", "/forgot/sent"] {
            assert_eq!(browser.get(path).await.error(), "", "nobody tried");
        }
        forgot(&mut browser, email).await;
        assert_eq!(
            count(&app, "password_resets"),
            0,
            "the next one is not held up"
        );
        // Whoever asks: another visitor too, and who did not ask.
        let mut other = Browser::new(&app);
        for browser in [&mut browser, &mut other] {
            for path in ["/forgot", "/forgot/sent"] {
                let page = browser.get(path).await;
                assert_eq!((page.status, page.error()), (200, &*down), "{path}");
                seen.push(plain(&page));
            }
        }
        let page = browser.post("/forgot", &[("email", "x")]).await;
        assert_eq!(page.status, 422);
        assert!(page.body.contains(&down) && page.body.contains(&error("email_invalid")));
        // The next one goes on as always.
        forgot(&mut browser, "another@example.com").await;
    }
    let (known, unknown) = seen.split_at(4);
    assert_eq!(known, unknown);
}

/// The other way round: what fails for a real address only is not shown.
#[tokio::test]
async fn a_refused_address_says_nothing() {
    let (settings, log) = with_mail().await;
    let (_dir, app, ada) = site(settings);
    refuse(&app, ada);
    let mut browser = Browser::new(&app);
    forgot(&mut browser, "refused@example.com").await;
    assert!(heard(&log).contains("RCPT TO:<refused@example.com>"));
    for path in ["/forgot", "/forgot/sent"] {
        assert_eq!(browser.get(path).await.error(), "", "{path}");
    }
}

#[tokio::test]
async fn how_often() {
    let (settings, log) = with_mail().await;
    let (_dir, app, _) = site(settings);
    let mut browser = Browser::new(&app);
    for email in [
        "",
        "x",
        "a@b@c",
        "Ada <ada>",
        "a@example.com, b@example.com",
    ] {
        let page = browser.post("/forgot", &[("email", email)]).await;
        assert_eq!((page.status, page.error()), (422, &*error("email_invalid")));
    }
    let long = format!("{}@example.com", "a".repeat(254 - 11));
    let page = browser.post("/forgot", &[("email", &long)]).await;
    assert_eq!(page.status, 422);
    for i in 0..6 {
        let mut browser = Browser::new(&app);
        browser.ip = [192, 0, 2, 0];
        let page = browser.post("/forgot", &[("email", "x")]).await;
        assert_eq!(page.status, if i < 5 { 422 } else { 429 });
        if i == 5 {
            assert_eq!(page.error(), error("too_many_requests"));
        }
    }

    // Eight at once: the ninth gets the same answer, and nothing happens.
    let all = app.mails.acquire_many(8).await.unwrap();
    let page = browser
        .post("/forgot", &[("email", "ada@example.com")])
        .await;
    assert_eq!((page.status, &*page.location), (303, "/forgot/sent"));
    drop(all);
    settled(&app).await;
    assert_eq!(heard(&log), "");
}

/// Go let in an address with a name before it.
#[tokio::test]
async fn an_old_address() {
    let (settings, log) = with_mail().await;
    let (_dir, app, _) = site(settings);
    write(&app, |tx| {
        users::create(tx, "Old <old@example.com>", "x", "Old")
    });
    let mut browser = Browser::new(&app);
    forgot(&mut browser, "Old <old@example.com>").await;
    assert_eq!(browser.get(&link(&log)).await.location, "/reset");
}

#[tokio::test]
async fn somebody_signed_in() {
    let (settings, log) = with_mail().await;
    let (_dir, app, _) = site(settings);
    let mut browser = signed_in(&app).await;
    assert_eq!(browser.get("/forgot").await.location, "/");
    forgot(&mut browser, "ada@example.com").await;
    let mut pages = vec![browser.get("/forgot/sent").await];
    let mut copy = Browser::new(&app);
    copy.cookies = browser.cookies.clone();
    // Near the end of the 30 days, which a link must not start again.
    let end = Timestamp::now().as_second() + 600;
    write(&app, |tx| {
        tx.execute(
            "UPDATE user_sessions SET deadline = ?, expires_at = ?",
            [end, end],
        )?;
        Ok(())
    });
    let opened = browser.get(&link(&log)).await;
    assert_eq!(opened.location, "/reset");
    assert!(browser.is_in().await && !copy.is_in().await, "a new token");
    let kept = write(&app, |tx| {
        let sql = "SELECT max(deadline) FROM user_sessions WHERE user_id IS NOT NULL";
        Ok(tx.query_row(sql, [], |r| r.get::<_, i64>(0))?)
    });
    assert_eq!(kept, end);
    pages.push(browser.get("/reset").await);
    pages.push(browser.get("/reset/x").await);
    pages.push(browser.post("/forgot", &[]).await);
    let status: Vec<_> = pages.iter().map(|p| p.status).collect();
    assert_eq!(status, [200, 200, 410, 422]);
    assert!(pages.iter().all(|p| p.body.contains("id=\"sidebar\"")));
}

/// Somebody who put their session into the browser, of nobody or of their account, does not get the link.
#[tokio::test]
async fn a_planted_session() {
    for signed_in in [false, true] {
        let (settings, log) = with_mail().await;
        let (_dir, app, ada) = site(settings);
        eve(&app);
        let mut attacker = Browser::new(&app);
        if signed_in {
            attacker.login("eve@example.com", PASSWORD).await;
        } else {
            forgot(&mut attacker, "eve@example.com").await;
            assert_eq!(attacker.get(&link(&log)).await.location, "/reset");
        }
        let planted = attacker.cookies["nutreek_session"].clone();
        let mut victim = Browser::new(&app);
        victim
            .cookies
            .insert("nutreek_session".into(), planted.clone());
        forgot(&mut Browser::new(&app), "ada@example.com").await;
        assert_eq!(victim.get(&link(&log)).await.location, "/reset");
        assert_ne!(victim.cookies["nutreek_session"], planted);
        let stolen = mark(&mut victim).await;

        let before = hash(&app, ada);
        assert_eq!(attacker.get("/reset").await.status, 410, "{signed_in}");
        let form = [("password", NEW), ("link", &*stolen)];
        assert_eq!(attacker.post("/reset", &form).await.status, 410);
        assert!(!attacker.is_in().await, "their row is gone");
        assert_eq!(hash(&app, ada), before);
        assert_eq!(count(&app, "user_sessions"), 1);
        assert_eq!(victim.is_in().await, signed_in, "the same account goes on");
        assert_eq!(choose(&mut victim, NEW).await.location, "/login");
        assert_ne!(hash(&app, ada), before);
    }
}

/// The form says which link it is for.
#[tokio::test]
async fn another_link_under_an_open_form() {
    let (settings, log) = with_mail().await;
    let (_dir, app, _) = site(settings);
    eve(&app);
    let mut browser = opened(&app, &log).await;
    let first = mark(&mut browser).await;
    forgot(&mut Browser::new(&app), "eve@example.com").await;
    assert_eq!(browser.get(&link(&log)).await.location, "/reset");
    for link in [Some(&*first), Some(""), None] {
        let mut form = vec![("password", NEW)];
        form.extend(link.map(|link| ("link", link)));
        assert_eq!(browser.post("/reset", &form).await.status, 410, "{link:?}");
    }
    assert_eq!(count(&app, "password_resets"), 2, "neither is used up");
    assert_eq!(choose(&mut browser, NEW).await.location, "/login");
    let mut other = Browser::new(&app);
    assert_eq!(other.login("eve@example.com", NEW).await.location, "/");
}

/// On a shared browser the link of one does not go on in the session of the next.
#[tokio::test]
async fn a_sign_in_drops_the_link() {
    let (settings, log) = with_mail().await;
    let (_dir, app, _) = site(settings);
    eve(&app);
    let mut browser = opened(&app, &log).await;
    let link = mark(&mut browser).await;
    browser.login("eve@example.com", PASSWORD).await;
    assert_eq!(browser.get("/reset").await.status, 410);
    let form = [("password", NEW), ("link", &*link)];
    assert_eq!(browser.post("/reset", &form).await.status, 410);
    assert_eq!(count(&app, "password_resets"), 1);
}

/// Through all the layers: no cache and no other site gets an address of these pages.
#[tokio::test]
async fn the_headers_of_a_link() {
    let (settings, _log) = with_mail().await;
    let (_dir, app, ada) = site(settings);
    let hash = super::super::recovery::hash("x");
    write(&app, |tx| {
        let now = Timestamp::now();
        let gap = jiff::SignedDuration::ZERO;
        let hour = now + jiff::SignedDuration::from_hours(1);
        password_resets::create(tx, ada, &hash, now, hour, gap)
    });
    let site = crate::wrap(crate::routes::router(&app), &crate::Proxies::default());
    for (path, status, private) in [
        ("/reset/x", 303, true),
        ("/reset/y", 410, true),
        ("/reset", 410, true),
        ("/forgot", 200, false),
    ] {
        let req = Request::get(path).body(Body::empty()).unwrap();
        let res = site.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), status, "{path}");
        let policy = res.headers().get_all("referrer-policy");
        let policy: Vec<_> = policy.iter().collect();
        let want = match private {
            true => "same-origin",
            false => "strict-origin-when-cross-origin",
        };
        assert_eq!(policy, [want], "{path}");
        let cache = res.headers().get_all("cache-control");
        assert_eq!(cache.iter().any(|v| v == "no-store"), private, "{path}");
    }
}
