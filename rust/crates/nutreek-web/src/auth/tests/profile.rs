//! The profile, the weigh-ins and the setup: what Go does otherwise. The rest is in `compare.py`.

use jiff::civil::Date;
use nutreek_store::{FoodId, household, templates, weeks, weight};

use super::account::{say, signed_in};
use super::*;

const PESO: &str = "/profile/peso";

fn today() -> Date {
    super::super::week::today()
}

fn count(app: &App, sql: &str) -> i64 {
    write(app, |tx| Ok(tx.query_row(sql, [], |row| row.get(0))?))
}

/// In Go a weight without a limit makes indices that are not numbers, and the account opens no page
/// any more (DV-194).
#[tokio::test]
async fn a_wrong_body_in_the_setup() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let good = [
        ("step", "1"),
        ("weight_kg", "80,5"),
        ("height_cm", "180"),
        ("birth_year", "1990"),
        ("sex", "M"),
    ];
    let wrong = [
        ("step", "1"),
        ("weight_kg", "1e308"),
        ("height_cm", "1"),
        ("birth_year", "3000"),
        ("sex", "x"),
    ];
    for form in [good, wrong] {
        let page = browser.post("/onboarding", &form).await;
        let next = "/onboarding?step=2";
        assert_eq!((page.status, &*page.location), (303, next));
        let p = write(&app, |tx| users::get(tx, ada)).profile;
        assert_eq!((p.weight_kg, p.height_cm), (Some(80.5), Some(180.0)));
        assert_eq!((p.birth_year, p.sex.as_deref()), (Some(1990), Some("M")));
        assert!(p.bmi.is_some_and(|bmi| (bmi - 24.8).abs() < 0.1));
        assert_eq!(browser.get("/profile").await.status, 200);
    }
}

/// Go sets up an account with any number: what it saved is no reason to open no page (DV-194, DV-202).
#[tokio::test]
async fn what_go_saved_without_limits() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    for (kg, cm) in [(1e308, 180.0), (80.0, 1e-200)] {
        write(&app, |tx| {
            let sql =
                "UPDATE users SET weight_kg = ?, height_cm = ?, birth_year = NULL, sex = NULL";
            Ok(tx.execute(sql, (kg, cm))?)
        });
        // The wrong fields keep what is saved, and the body is known now.
        let form = [
            ("step", "1"),
            ("weight_kg", "x"),
            ("height_cm", "x"),
            ("birth_year", "1990"),
            ("sex", "M"),
        ];
        let page = browser.post("/onboarding", &form).await;
        assert_eq!((page.status, &*page.location), (303, "/onboarding?step=2"));
        let p = write(&app, |tx| users::get(tx, ada)).profile;
        assert_eq!((p.weight_kg, p.birth_year), (Some(kg), Some(1990)));
        assert_eq!((p.bmi, p.bmr), (None, None));
        for path in ["/profile", "/onboarding?step=2", "/"] {
            assert_eq!(browser.get(path).await.status, 200, "{path}, {kg} {cm}");
        }
    }
    write(&app, |tx| {
        let sql = "INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100,
                       carbs_per_100, fat_per_100) VALUES (90001, 'local', 'Rice', 'g', 350, 7, 78, 1)";
        tx.execute(sql, [])?;
        household::add(tx, ada, "Bea", 2000.0)?;
        let week = weeks::open(tx, ada, today())?.id;
        let meal = weeks::add_meal(tx, ada, week, 0, "Lunch", "", "")?;
        weeks::add_item(tx, ada, meal, FoodId::Ingredient(90001), 80.0, "g")
    });
    for kcal in ["1e-320", "1e-304", "1e-13", "1e-11", "0.001"] {
        let form = [("step", "2"), ("target_kcal", kcal)];
        assert_eq!(browser.post("/onboarding", &form).await.status, 303);
        write(&app, |tx| Ok(tx.execute("DELETE FROM shopping_lists", [])?));
        for path in ["/shopping-list", "/", "/profile"] {
            assert_eq!(browser.get(path).await.status, 200, "{path}, {kcal}");
        }
    }
}

/// Nothing that can be read changes nothing, as in Go.
#[tokio::test]
async fn nothing_to_read_in_the_setup() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let full = [
        ("weight_kg", "80"),
        ("height_cm", "180"),
        ("birth_year", "1990"),
        ("sex", "M"),
        ("target_kcal", "2000"),
        ("target_protein", "150"),
    ];
    assert_eq!(browser.post("/profile", &full).await.status, 303);
    let saved = || format!("{:?}", write(&app, |tx| users::get(tx, ada)).profile);
    let before = saved();
    for form in [
        [("step", "1"), ("weight_kg", "x")],
        [("step", "2"), ("target_kcal", "x")],
    ] {
        assert_eq!(browser.post("/onboarding", &form).await.status, 303);
        assert_eq!(saved(), before);
    }
}

/// The setup can be done again, and makes a template each time (DV-198).
#[tokio::test]
async fn templates_not_without_end() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let have = count(&app, "SELECT count(*) FROM meal_templates");
    write(&app, |tx| {
        for i in have..templates::MAX as i64 - 1 {
            templates::create(tx, ada, &i.to_string())?;
        }
        Ok(())
    });
    for _ in 0..2 {
        let form = [("step", "3"), ("template_name", "Mine")];
        let page = browser.post("/onboarding", &form).await;
        assert_eq!(page.location, "/onboarding?step=4");
        let have = count(&app, "SELECT count(*) FROM meal_templates");
        assert_eq!(have, templates::MAX as i64);
    }
}

/// The day of a weigh-in and the length of its note (DV-196).
#[tokio::test]
async fn the_limits_of_a_weigh_in() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let (day, tomorrow) = (today().to_string(), today().tomorrow().unwrap().to_string());
    let long = "\u{e8}".repeat(weight::MAX_NOTE);
    let longer = format!("{long}x");
    for (date, note, said) in [
        (&*tomorrow, "", say("weight.error.date")),
        ("1899-12-31", "", say("weight.error.date")),
        (
            &day,
            &*longer,
            "The note is too long (max 200 characters).".into(),
        ),
    ] {
        let form = [("weight_kg", "80,5"), ("measured_at", date), ("note", note)];
        let page = browser.post(PESO, &form).await;
        assert_eq!(page.status, 422, "{date}");
        assert!(page.body.contains(&said), "{date}");
        assert!(page.body.contains("value=\"80,5\""), "{date}");
        assert!(page.body.contains("data-open-on-load>"), "{date}");
    }
    assert_eq!(count(&app, "SELECT count(*) FROM weight_logs"), 0);
    for date in ["1900-01-01", &day] {
        let form = [
            ("weight_kg", "80,5"),
            ("measured_at", date),
            ("note", &long),
        ];
        assert_eq!(browser.post(PESO, &form).await.location, PESO, "{date}");
    }
    assert_eq!(count(&app, "SELECT count(*) FROM weight_logs"), 2);
}

/// A weigh-in of another is not there, whoever asks.
#[tokio::test]
async fn a_weigh_in_of_another() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let log = write(&app, |tx| {
        let bob = users::create(tx, "bob@example.com", "x", "Bob")?;
        weight::log(tx, bob, today(), 91.0, None)
    });
    for id in [log, log + 1] {
        let page = browser.post(&format!("{PESO}/{id}/delete"), &[]).await;
        assert_eq!(page.status, 404);
    }
    assert_eq!(count(&app, "SELECT count(*) FROM weight_logs"), 1);
}

/// Saved as it was read, a form that is not read whole would empty the rest (DV-197).
#[tokio::test]
async fn a_form_not_read_whole() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let full = [("weight_kg", "80"), ("height_cm", "180")];
    assert_eq!(browser.post("/profile", &full).await.status, 303);
    let token = url_query(&browser.form_token().await);
    let day = today();
    for (path, form) in [
        ("/profile", "weight_kg=70&height_cm=%G1".to_owned()),
        (PESO, format!("weight_kg=70&measured_at={day}&note=%G1")),
        ("/onboarding", "step=1&weight_kg=70&height_cm=%G1".into()),
    ] {
        let form = format!("csrf_token={token}&{form}");
        let page = browser.send("POST", path, &form).await;
        assert_eq!(page.status, 400, "{path}");
    }
    let p = write(&app, |tx| users::get(tx, ada)).profile;
    assert_eq!((p.weight_kg, p.height_cm), (Some(80.0), Some(180.0)));
    assert_eq!(count(&app, "SELECT count(*) FROM weight_logs"), 0);
}

/// A change that waits for the database is not made once the session ended (DV-197).
#[tokio::test]
async fn the_session_ends_meanwhile() {
    let (_dir, app, ada) = site(Settings::default());
    let log = write(&app, |tx| {
        weight::log(tx, ada, "2026-01-05".parse().unwrap(), 80.0, None)
    });
    let day = today().to_string();
    let delete = format!("{PESO}/{log}/delete");
    let changes: [(&str, &[(&str, &str)]); 4] = [
        ("/profile", &[("weight_kg", "70")]),
        (PESO, &[("weight_kg", "70"), ("measured_at", &day)]),
        (&delete, &[]),
        ("/onboarding", &[("step", "5")]),
    ];
    for (path, form) in changes {
        let mut browser = signed_in(&app).await;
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
    let user = write(&app, |tx| users::get(tx, ada));
    assert_eq!(user.profile.weight_kg, None);
    assert!(user.onboarding_completed_at.is_none());
    assert_eq!(count(&app, "SELECT count(*) FROM weight_logs"), 1);
}
