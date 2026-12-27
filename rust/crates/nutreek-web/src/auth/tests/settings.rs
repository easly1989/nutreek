//! The You page, the pages of Settings that are not of the account, their switches and the meal times.

use nutreek_store::meal_times::{self, MealTime};

use super::account::{say, signed_in};
use super::*;

const PAGES: [&str; 6] = [
    "/tu",
    "/settings",
    "/settings/aspetto",
    "/settings/orari",
    "/settings/elenchi",
    "/settings/app",
];
const SWITCHES: [(&str, &str, &str); 4] = [
    ("/settings/keep-awake", "keep_awake", "/settings/aspetto"),
    (
        "/settings/show-meal-times",
        "show_meal_times",
        "/settings/orari",
    ),
    (
        "/settings/recipe-photos",
        "show_recipe_photos",
        "/settings/elenchi",
    ),
    (
        "/settings/workouts-in-goal",
        "workouts_in_goal",
        "/settings/elenchi",
    ),
];

fn switches(app: &App, user: UserId) -> [bool; 4] {
    let user = write(app, |tx| users::get(tx, user));
    [
        user.keep_awake,
        user.show_meal_times,
        user.show_recipe_photos,
        user.workouts_in_goal,
    ]
}

fn times(app: &App, user: UserId) -> Vec<MealTime> {
    write(app, |tx| meal_times::list(tx, user))
}

#[tokio::test]
async fn the_pages() {
    let (_dir, app, ada) = site(Settings {
        owner_email: "ada@example.com".into(),
        ..Settings::default()
    });
    let mut browser = Browser::new(&app);
    for path in PAGES {
        assert_eq!(browser.get(path).await.location, "/login", "{path}");
    }
    browser.login("ada@example.com", PASSWORD).await;
    for path in PAGES {
        let page = browser.get(path).await;
        assert_eq!(page.status, 200, "{path}");
        let you = "<a href=\"/tu\" class=\"nav-link is-active\" aria-current=\"page\">";
        assert!(page.body.contains(you), "{path}");
        let script = page.body.contains("data-mt-edit], [data-mt-add]");
        assert_eq!(script, path == "/settings/orari", "{path}");
    }
    let you = browser.get("/tu").await.body;
    assert!(you.contains("href=\"/admin/panel\""));
    assert!(!you.contains("href=\"/coach\""));
    write(&app, |tx| users::set_coach(tx, ada, true));
    assert!(browser.get("/tu").await.body.contains("href=\"/coach\""));

    let look = browser.get("/settings/aspetto").await.body;
    for part in [
        "value=\"\" role=\"radio\" aria-checked=\"true\"",
        "data-appearance-mode=\"sistema\" aria-checked=\"true\"",
        "data-appearance-accent=\"bosco\" aria-checked=\"true\"><span class=\"swatch-dot\" style=\"background:#2F7A55\"",
    ] {
        assert!(look.contains(part), "{part}");
    }
}

/// A switch is on when one of the values sent under its name is 1.
#[tokio::test]
async fn the_switches() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    for (i, (path, name, back)) in SWITCHES.into_iter().enumerate() {
        for (form, on) in [
            (&[(name, "0"), (name, "1")][..], true),
            (&[(name, "0")], false),
            (&[(name, "1")], true),
            (&[(name, "on"), ("other", "1")], false),
            (&[], false),
        ] {
            let page = browser.post(path, form).await;
            assert_eq!((page.status, &*page.location), (303, back), "{path}");
            assert_eq!(switches(&app, ada)[i], on, "{path} {form:?}");
        }
    }
    browser.extra = Some(("hx-request", "false".into())); // any text counts
    let page = browser
        .post("/settings/keep-awake", &[("keep_awake", "1")])
        .await;
    assert_eq!((page.status, &*page.body), (204, ""));
    assert!(switches(&app, ada)[0]);

    // With the token in a header, a body that Go cannot read is refused.
    browser.extra = None;
    let token = browser.form_token().await;
    browser.extra = Some(("x-csrf-token", token));
    let page = browser
        .send("POST", "/settings/keep-awake", "keep_awake=0&x=%zz")
        .await;
    let refused = i18n::t(Lang::En, "week.error.invalid_ids") + "\n";
    assert_eq!((page.status, page.body), (400, refused));
    assert!(switches(&app, ada)[0]);
}

#[tokio::test]
async fn the_meal_times() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let mut post = async |name: &str, start: &str, end: &str| {
        let form = [("name", name), ("start_time", start), ("end_time", end)];
        let page = browser.post("/settings/meal-times", &form).await;
        assert_eq!((page.status, &*page.location), (303, "/settings/orari"));
        browser.get("/settings/orari").await.body
    };
    let invalid = say("meal_times.flash.invalid_time");
    let long = say("week.flash.name_too_long");

    let page = post(" Lunch <b> ", " 12:30 ", " 13:00 ").await;
    assert!(
        page.contains("data-name=\"Lunch &#60;b&#62;\" data-start=\"12:30\" data-end=\"13:00\"")
    );
    assert!(!page.contains(&invalid) && !page.contains(&long));
    let unnamed = say("week.flash.meal_name_required");
    for name in ["", " "] {
        // Also with a wrong time: the name is said first.
        let page = post(name, "", "").await;
        assert!(
            page.contains(&unnamed) && !page.contains(&invalid),
            "{name:?}"
        );
    }
    for (name, start, end) in [("x", "", ""), ("x", "9:00", ""), ("x", "12:00", "12:00")] {
        assert!(
            post(name, start, end).await.contains(&invalid),
            "{name} {start} {end}"
        );
    }
    // The length is said first.
    assert!(post(&"è".repeat(201), "", "").await.contains(&long));
    assert!(!post(&"è".repeat(200), "08:00", "").await.contains(&long));
    let set = times(&app, ada);
    let set: Vec<_> = set
        .iter()
        .map(|t| (t.name.len(), &*t.start, &*t.end))
        .collect();
    assert_eq!(set, [(400, "08:00", ""), (9, "12:30", "13:00")]);

    let gone = browser
        .post("/settings/meal-times/delete", &[("name", " lunch <B> ")])
        .await;
    assert_eq!((gone.status, &*gone.location), (303, "/settings/orari"));
    assert_eq!(times(&app, ada).len(), 1);

    // Go shows a list that could not be read as empty (DV-125).
    write(&app, |tx| {
        Ok(tx.execute("DROP TABLE meal_time_defaults", [])?)
    });
    assert_eq!(browser.get("/settings/orari").await.status, 500);
}

/// A switch or a meal time that waits for the database is not saved once the session ended (DV-126).
#[tokio::test]
async fn the_session_ends_meanwhile() {
    let meal = [("name", "Lunch"), ("start_time", "12:00"), ("end_time", "")];
    let on = [("keep_awake", "1")];
    for (path, form) in [
        ("/settings/keep-awake", &on[..]),
        ("/settings/meal-times", &meal),
    ] {
        let (_dir, app, ada) = site(Settings::default());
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
        assert!(
            !switches(&app, ada)[0] && times(&app, ada).is_empty(),
            "{path}"
        );
    }
}
