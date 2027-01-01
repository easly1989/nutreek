//! The templates, what fills or empties a week and its files: what Go does otherwise. The rest is in
//! `compare.py`.

use jiff::civil::{Date, date};
use nutreek_store::export::Unread;
use nutreek_store::templates;
use nutreek_store::weeks;

use super::super::week::files::{Import, why_not};
use super::account::{say, signed_in};
use super::*;

const MONDAY: Date = date(2026, 11, 2);
const WEEK: &str = "/?start=2026-11-02";
const IMPORT: &str = "/week/2026-11-02/import";
const START: (&str, &str) = ("start", "2026-11-02");
const HEAD: &str = "giorno,pasto,tipo,nome,quantita,unita\n";

/// The templates, their meals and the weeks, to see that nothing changed.
fn state(app: &App) -> String {
    write(app, |tx| {
        let mut out = String::new();
        for sql in [
            "SELECT id || '|' || user_id || '|' || name || '|' || is_active FROM meal_templates ORDER BY id",
            "SELECT id || '|' || template_id || '|' || name || '|' || sort_order FROM meal_template_slots ORDER BY id",
            "SELECT id || '|' || week_start FROM weekly_plans ORDER BY id",
            "SELECT id || '|' || name FROM meals ORDER BY id",
        ] {
            let mut read = tx.prepare(sql)?;
            let rows: Vec<String> = read
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            out += &rows.join("\n");
            out += "\n--\n";
        }
        Ok(out)
    })
}

/// A template with a meal of every day.
fn template(app: &App, user: UserId, name: &str) -> (i64, i64) {
    write(app, |tx| {
        let template = templates::create(tx, user, name)?;
        let slot = templates::add_slot(tx, user, template, -1, "Lunch")?;
        Ok((template, slot))
    })
}

fn bob(app: &App) -> UserId {
    write(app, |tx| users::create(tx, "bob@example.com", "x", "Bob"))
}

/// The files of `Browser::post`: a form with a file.
async fn upload(browser: &mut Browser<'_>, path: &str, file: &str) -> Page {
    let token = browser.form_token().await;
    let body = format!(
        "--b\r\nContent-Disposition: form-data; name=\"csrf_token\"\r\n\r\n{token}\r\n\
         --b\r\nContent-Disposition: form-data; name=\"csv_file\"; filename=\"a.csv\"\r\n\r\n{file}\r\n--b--\r\n"
    );
    let kind = ("content-type", "multipart/form-data; boundary=b");
    browser.send_with("POST", path, kind, &body).await
}

/// One of another answers as one that is not there, and stays as it is (DV-205); a meal is taken from
/// its own template only (DV-207).
#[tokio::test]
async fn the_template_of_another() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let bob = bob(&app);
    let (bobs, slot) = template(&app, bob, "Theirs");
    let (mine, _) = template(&app, ada, "Mine");
    let before = state(&app);
    let gone = bobs + 100;
    let mut said = Vec::new();
    for id in [bobs, gone] {
        let page = browser.get(&format!("/templates/{id}")).await;
        said.push((page.status, page.body));
        let ids = slot.to_string();
        let delete = format!("/slots/{slot}/delete");
        let changes: [(&str, &[(&str, &str)]); 7] = [
            ("", &[("name", "Mine now")]),
            ("", &[("name", "")]),
            ("/activate", &[]),
            ("/delete", &[]),
            ("/slots", &[("day_of_week", "0"), ("slot_name", "X")]),
            ("/days/-1/slots/reorder", &[("ids", &ids)]),
            (&delete, &[]),
        ];
        for (path, form) in changes {
            let page = browser.post(&format!("/templates/{id}{path}"), form).await;
            assert_eq!(page.status, 404, "{path}");
            said.push((page.status, page.body));
        }
    }
    let (theirs, gone) = said.split_at(said.len() / 2);
    assert!(theirs == gone);
    let page = browser
        .post(&format!("/templates/{mine}/slots/{slot}/delete"), &[])
        .await;
    assert_eq!(page.status, 404);
    assert_eq!(state(&app), before);

    let form = [START, ("template_id", &*bobs.to_string())];
    assert_eq!(
        browser.post("/week/apply-template", &form).await.location,
        WEEK
    );
    let page = browser.get(WEEK).await.body;
    assert!(page.contains(&say("week.flash.template_invalid")));
    assert_eq!(state(&app), before, "nor a week for it");
}

/// The limits, with what was typed back in its field; and one in use stays (DV-05).
#[tokio::test]
async fn templates_and_meals_have_an_end() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let (first, _) = template(&app, ada, "First");
    write(&app, |tx| {
        for _ in 1..templates::MAX_SLOTS {
            templates::add_slot(tx, ada, first, 0, "Snack")?;
        }
        let sql = "SELECT count(*) FROM meal_templates";
        let have: i64 = tx.query_row(sql, [], |r| r.get(0))?;
        for i in have..templates::MAX {
            templates::create(tx, ada, &i.to_string())?;
        }
        Ok(())
    });
    let before = state(&app);
    let page = browser.post("/templates", &[("name", "One <more>")]).await;
    assert_eq!(page.status, 422);
    assert!(page.body.contains("too many templates (max 200)"));
    assert!(page.body.contains("value=\"One &#60;more&#62;\""));
    let path = format!("/templates/{first}");
    let form = [("day_of_week", "3"), ("slot_name", "One more")];
    let page = browser.post(&format!("{path}/slots"), &form).await;
    assert_eq!(page.status, 422);
    assert!(page.body.contains("too many meals (max 100)"));
    assert_eq!(page.body.matches("value=\"One more\"").count(), 1);
    assert_eq!(state(&app), before);

    let form = [START, ("template_id", &*first.to_string())];
    assert_eq!(
        browser.post("/week/apply-template", &form).await.location,
        WEEK
    );
    let before = state(&app);
    let page = browser.post(&format!("{path}/delete"), &[]).await;
    assert_eq!((page.status, &*page.location), (303, &*path));
    let page = browser.get(&path).await.body;
    assert!(page.contains(&say("templates.flash.in_use")));
    assert_eq!(state(&app), before);
}

/// Each meal has its two buttons, and the one that would leave the list is off (DV-214).
#[tokio::test]
async fn reordering_has_buttons() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let (id, _) = template(&app, ada, "Mine");
    write(&app, |tx| templates::add_slot(tx, ada, id, -1, "Dinner"));
    let page = browser.get(&format!("/templates/{id}")).await.body;
    let buttons: Vec<(bool, bool)> = page
        .split("<button type=\"button\" data-move=\"")
        .skip(1)
        .map(|b| {
            let tag = b.split_once('>').unwrap().0;
            (
                tag.starts_with("up"),
                tag.contains("aria-disabled=\"true\""),
            )
        })
        .collect();
    assert_eq!(
        buttons,
        [(true, true), (false, false), (true, false), (false, true)]
    );
    assert!(page.contains("aria-label=\"Move Lunch down\""));
    assert!(page.contains("data-move-status"));
}

/// A form without its day must not touch the week of today (DV-212).
#[tokio::test]
async fn a_form_not_read_whole() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    write(&app, |tx| {
        let today = super::super::week::today();
        let week = weeks::open(tx, ada, today)?.id;
        weeks::add_meal(tx, ada, week, 0, "Lunch", "", "").map(drop)
    });
    let before = state(&app);
    let token = url_query(&browser.form_token().await);
    let form = format!("csrf_token={token}&start=%G1");
    for path in ["reset", "copy-previous", "apply-template", "generate"] {
        let page = browser.send("POST", &format!("/week/{path}"), &form).await;
        assert_eq!(page.status, 400, "{path}");
    }
    assert_eq!(state(&app), before);
}

/// A refusal says why and leaves no week behind (DV-30).
#[tokio::test]
async fn a_week_that_cannot_be_filled() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let before = state(&app);
    for (path, why) in [
        ("apply-template", "select_template"),
        ("copy-previous", "previous_empty"),
        ("generate", "no_target"),
    ] {
        let page = browser.post(&format!("/week/{path}"), &[START]).await;
        assert_eq!((page.status, &*page.location), (303, WEEK), "{path}");
        let page = browser.get(WEEK).await.body;
        assert!(page.contains(&say(&format!("week.flash.{why}"))), "{path}");
        assert_eq!(state(&app), before, "{path}");
    }
}

/// What a file may ask for (DV-210), and one import at a time (DV-211).
#[tokio::test]
async fn an_import_has_an_end() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    write(&app, |tx| {
        let week = weeks::open(tx, ada, MONDAY)?.id;
        weeks::add_meal(tx, ada, week, 0, "Lunch", "", "").map(drop)
    });
    let row = |name: &str| format!("Lunedi,Lunch,ingrediente,{name},5,g\n");
    let long = "é".repeat(5000);
    let names: String = (0..200).map(|i| row(&format!("{long}{i}"))).collect();
    let many: String = (0..301).map(|i| row(&i.to_string())).collect();
    for (file, want) in [
        (" ".repeat((2 << 20) + 1), say("week.flash.file_too_large")),
        (format!("{HEAD}{many}"), "300 different".to_owned()),
        (format!("{HEAD}{names}"), format!("{}…, ", "é".repeat(60))),
        ("a\"b".to_owned(), say("week.flash.invalid_csv")),
    ] {
        let page = upload(&mut browser, IMPORT, &file).await;
        assert_eq!((page.status, &*page.location), (303, WEEK), "{want}");
        let page = browser.get(WEEK).await.body;
        assert!(page.contains(&want), "{want}");
        assert!(!page.contains(&"é".repeat(61)), "{want}");
        assert!(page.matches(&"é".repeat(60)).count() <= 20, "{want}");
    }
    // Without a file, and in a body of another kind.
    let page = browser.post(IMPORT, &[]).await;
    assert_eq!((page.status, &*page.location), (303, WEEK));
    let page = browser.get(WEEK).await.body;
    assert!(page.contains(&say("week.flash.select_csv")));

    let turn = app.imports.clone().acquire_owned().await.unwrap();
    let page = upload(&mut browser, IMPORT, HEAD).await;
    assert_eq!((page.status, &*page.retry_after), (503, "5"));
    drop(turn);
    let file = format!("{HEAD}{}", row("Nothing"));
    assert_eq!(upload(&mut browser, IMPORT, &file).await.status, 303);
    let page = browser.get(WEEK).await.body;
    assert!(page.contains("Ingredients not found: Nothing"), "{page}");

    // While one of the same user goes on, another is refused, and one of somebody else is not.
    let all = &app.importing;
    let first = Import::start(all, ada.get());
    assert!(first.is_some());
    assert_eq!(upload(&mut browser, IMPORT, &file).await.status, 303);
    let page = browser.get(WEEK).await.body;
    assert!(page.contains(&say("week.flash.import_running")));
    assert!(!page.contains("Nothing"));
    assert!(Import::start(all, bob(&app).get()).is_some());
    drop(first);
    assert_eq!(upload(&mut browser, IMPORT, &file).await.status, 303);
    assert!(browser.get(WEEK).await.body.contains("Nothing"));
    assert!(all.lock().unwrap().is_empty());

    for lang in [Lang::En, Lang::It] {
        let slow = why_not(lang, Unread::TooSlow);
        assert_eq!(slow, i18n::t(lang, "week.flash.csv_too_slow"));
        assert_ne!(slow, "week.flash.csv_too_slow");
    }
}

/// A change that waits for the database is not made once the session ended (DV-212).
#[tokio::test]
async fn the_session_ends_meanwhile() {
    let (_dir, app, ada) = site(Settings::default());
    let (mine, slot) = template(&app, ada, "Mine");
    write(&app, |tx| {
        let week = weeks::open(tx, ada, MONDAY)?.id;
        weeks::add_meal(tx, ada, week, 0, "Lunch", "", "").map(drop)
    });
    let before = state(&app);
    let own = |path: &str| format!("/templates/{mine}{path}");
    let (ids, id) = (slot.to_string(), mine.to_string());
    let slot = own(&format!("/slots/{slot}/delete"));
    let changes: [(&str, &[(&str, &str)]); 12] = [
        ("/templates", &[("name", "New")]),
        (&own(""), &[("name", "New")]),
        (&own("/activate"), &[]),
        (&own("/delete"), &[]),
        (
            &own("/slots"),
            &[("day_of_week", "0"), ("slot_name", "New")],
        ),
        (&own("/days/-1/slots/reorder"), &[("ids", &ids)]),
        (&slot, &[]),
        ("/week/apply-template", &[START, ("template_id", &id)]),
        ("/week/copy-previous", &[START]),
        ("/week/generate", &[START]),
        ("/week/reset", &[START]),
        (IMPORT, &[]),
    ];
    for (i, (path, form)) in (0..).zip(changes) {
        let mut browser = Browser::new(&app);
        browser.ip[2] = i; // an address signs in five times a minute
        let page = browser.login("ada@example.com", PASSWORD).await;
        assert_eq!(page.status, 303);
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
        let page = if path == IMPORT {
            upload(&mut browser, path, HEAD).await
        } else {
            browser.post(path, form).await
        };
        meanwhile.await.unwrap().unwrap();
        assert_eq!((page.status, &*page.location), (303, "/login"), "{path}");
        assert_eq!(state(&app), before, "{path}");
    }
}
