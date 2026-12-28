//! The week of who is signed in: what Go does otherwise.

use super::account::signed_in;
use super::*;

const WEEK: &str = "/?start=2026-11-02&day=2026-11-04";

fn meals(app: &App) -> i64 {
    write(app, |tx| {
        Ok(tx.query_row("SELECT COUNT(*) FROM meals", [], |row| row.get(0))?)
    })
}

#[tokio::test]
async fn the_week() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let fill = "action=\"/week/copy-previous\"";
    assert!(browser.get(WEEK).await.body.contains(fill));

    // A reminder leaves the week to be filled (DV-130), a meal does not.
    let form = [
        ("day_of_week", "2"),
        ("name", "Pill"),
        ("start_time", "08:00"),
    ];
    let page = browser.post("/reminders?start=2026-11-02", &form).await;
    assert_eq!((page.status, &*page.location), (303, WEEK));
    let page = browser.get(WEEK).await.body;
    assert!(page.contains(fill) && page.contains("Pill"));
    let form = [("day_of_week", "2"), ("name", "Lunch")];
    browser.post("/meals?start=2026-11-02", &form).await;
    assert!(!browser.get(WEEK).await.body.contains(fill));
    assert_eq!(meals(&app), 2);

    // A refusal keeps the day (DV-134); one without a day cannot.
    let day = [
        ("day_of_week", "2"),
        ("name", "Pill"),
        ("start_time", "09:00"),
        ("end_time", "08:00"),
    ];
    let none = [("day_of_week", "7"), ("name", "Pill")];
    for (form, to) in [(&day[..], WEEK), (&none, "/?start=2026-11-02")] {
        let page = browser.post("/reminders?start=2026-11-02", form).await;
        assert_eq!((page.status, &*page.location), (303, to));
    }
    assert_eq!(meals(&app), 2);

    // Go says that the tour is dismissed when it could not be saved (DV-132).
    write(&app, |tx| {
        Ok(tx.execute_batch(
            "CREATE TRIGGER no_tour BEFORE UPDATE OF tour_dismissed_at ON users
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )?)
    });
    for path in ["/tour/dismiss", "/tour/restart"] {
        assert_eq!(browser.post(path, &[]).await.status, 500, "{path}");
    }
}

/// A change of the week that waits for the database is not made once the session ended (DV-131).
#[tokio::test]
async fn the_session_ends_meanwhile() {
    let meal = [("day_of_week", "2"), ("name", "Lunch")];
    for (path, form) in [("/meals", &meal[..]), ("/tour/dismiss", &[])] {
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
        let user = write(&app, |tx| users::get(tx, ada));
        assert!(
            meals(&app) == 0 && user.tour_dismissed_at.is_none(),
            "{path}"
        );
    }
}

/// No page shows the note of a workout: it is stored all the same, and "as yesterday" copies it.
#[tokio::test]
async fn the_note_of_a_workout() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let form = [
        ("activity_id", "1"),
        ("logged_at", "2026-11-03"),
        ("duration_minutes", "30"),
        ("note", " Hills "),
    ];
    browser.post("/allenamento?start=2026-11-02", &form).await;
    let copy = [("logged_at", "2026-11-04")];
    browser
        .post("/allenamento/copy?start=2026-11-02", &copy)
        .await;
    let notes: Vec<String> = write(&app, |tx| {
        let mut read = tx.prepare("SELECT note FROM workout_logs ORDER BY id")?;
        let notes = read.query_map([], |row| row.get(0))?;
        Ok(notes.collect::<Result<_, _>>()?)
    });
    assert_eq!(notes, ["Hills", "Hills"]);
}
