//! The shopping list: what Go does otherwise, and what no page shows. The rest is in `compare.py`.

use super::account::signed_in;
use super::*;
use crate::auth::shopping::Added;

const LIST: &str = "/shopping-list?week=2026-11-02";

/// The id of the list of a page.
fn id_of(page: &str) -> &str {
    let (before, _) = page.split_once("/user-items\"").unwrap();
    before.rsplit('/').next().unwrap()
}

/// Opens the list of a week: where its items are added.
async fn opened(browser: &mut Browser<'_>) -> String {
    let page = browser.get(LIST).await;
    assert_eq!(page.status, 200);
    let id = id_of(&page.body);
    format!("/shopping-list/{id}/user-items?week=2026-11-02")
}

fn items(app: &App) -> i64 {
    write(app, |tx| {
        let count = "SELECT COUNT(*) FROM shopping_user_items";
        Ok(tx.query_row(count, [], |row| row.get(0))?)
    })
}

#[tokio::test]
async fn an_item_sent_again() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let add = opened(&mut browser).await;
    browser.extra = Some(("x-shop-queue", "1".into()));
    let item = |cid| [("description", "Foil"), ("cid", cid)];
    for (cid, want) in [("a", 1), ("a", 1), ("b", 2), ("", 3), ("", 4)] {
        assert_eq!(browser.post(&add, &item(cid)).await.status, 204);
        assert_eq!(items(&app), want, "{cid}");
    }

    // One that failed is not taken for done.
    write(&app, |tx| {
        Ok(tx.execute_batch(
            "CREATE TRIGGER no_item BEFORE INSERT ON shopping_user_items
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )?)
    });
    assert_eq!(browser.post(&add, &item("c")).await.status, 500);
    write(&app, |tx| Ok(tx.execute_batch("DROP TRIGGER no_item")?));
    assert_eq!(browser.post(&add, &item("c")).await.status, 204);
    assert_eq!(items(&app), 5);

    // One saved stays done when its second send fails: the session ends while it waits.
    let db = app.db.clone();
    let (held, holding) = tokio::sync::oneshot::channel();
    let meanwhile = tokio::spawn(async move {
        db.write(move |tx| {
            let _ = held.send(());
            std::thread::sleep(Duration::from_millis(500));
            Ok(tx.execute("DELETE FROM user_sessions", []).map(drop)?)
        })
        .await
    });
    holding.await.unwrap();
    assert_eq!(browser.post(&add, &item("c")).await.status, 303);
    meanwhile.await.unwrap().unwrap();
    let mut browser = signed_in(&app).await;
    browser.extra = Some(("x-shop-queue", "1".into()));
    assert_eq!(browser.post(&add, &item("c")).await.status, 204);
    assert_eq!(items(&app), 5);
}

#[test]
fn the_ids_of_the_queue_are_kept_for_a_day() {
    let (added, start) = (Added::default(), Instant::now());
    let [ada, bob] = [1, 2].map(|id| UserId::new(id).unwrap());
    added.put(ada, "a".into(), start);
    let day = Duration::from_secs(24 * 3600);
    assert!(added.has(ada, "a", start) && !added.has(bob, "a", start));
    assert!(!added.has(ada, "a", start + day));
    for n in 0..Added::MAX {
        added.put(bob, n.to_string(), start);
    }
    assert!(added.has(ada, "a", start), "another's ids do not go");
    assert!(!added.has(bob, "0", start), "they are not kept without end");
    assert!(added.has(bob, "4999", start));
}

/// A change of the list that waits for the database is not made once the session ended (DV-160).
#[tokio::test]
async fn the_session_ends_meanwhile() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let add = opened(&mut browser).await;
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
    let item = [("description", "Foil"), ("cid", "a")];
    let page = browser.post(&add, &item).await;
    meanwhile.await.unwrap().unwrap();
    assert_eq!((page.status, &*page.location), (303, "/login"));
    assert_eq!(items(&app), 0);
    // And its id is free.
    let mut browser = signed_in(&app).await;
    browser.post(&add, &item).await;
    assert_eq!(items(&app), 1);
}

/// A pair that cannot be read may be the state: nothing flips (DV-160).
#[tokio::test]
async fn what_is_not_read_does_not_flip() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let add = opened(&mut browser).await;
    browser.post(&add, &[("description", "Foil")]).await;
    let token = url_query(&browser.form_token().await).to_string();
    for (path, field) in [("toggle", "checked"), ("ignore", "ignored")] {
        let path = format!("/shopping-list/user-items/1/{path}");
        for (state, want) in [("%G1", 400), ("1", 303)] {
            let form = format!("csrf_token={token}&{field}={state}");
            assert_eq!(browser.send("POST", &path, &form).await.status, want);
            let on: bool = write(&app, |tx| {
                let read = format!("SELECT {field} FROM shopping_user_items");
                Ok(tx.query_row(&read, [], |row| row.get(0))?)
            });
            assert_eq!(on, want == 303, "{path}");
        }
    }
}

/// The page asks for its list by itself: a message waits for a page that shows it (DV-161).
#[tokio::test]
async fn a_refresh_leaves_the_message() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let add = opened(&mut browser).await;
    browser.post(&add, &[]).await;
    browser.extra = Some(("x-shop-refresh", "1".into()));
    let list = browser.get(LIST).await.body;
    assert!(list.trim_start().starts_with("<div id=\"shop-list\""));
    browser.extra = None;
    let message = i18n::t(Lang::En, "shopping.flash.description_required");
    assert!(browser.get(LIST).await.body.contains(&message));
}

#[tokio::test]
async fn the_first_and_the_last_week() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    for day in ["0000-01-01", "0000-01-03", "9999-12-27", "9999-12-31"] {
        let path = format!("/shopping-list?week={day}&weeks=4");
        assert_eq!(browser.get(&path).await.status, 200, "{day}");
        let path = format!("/shopping-list/generate?week={day}&weeks=4");
        assert_eq!(browser.post(&path, &[]).await.status, 303, "{day}");
    }
    // The weeks after the last one are not the last one again.
    write(&app, |tx| {
        Ok(tx.execute_batch(
            "INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100,
                 carbs_per_100, fat_per_100, created_by)
                 VALUES (9001, 'local', 'Rice', 'g', 350, 7, 78, 1, 1);
             INSERT INTO weekly_plans (id, user_id, week_start) VALUES (9001, 1, '9999-12-27');
             INSERT INTO meals (id, weekly_plan_id, day_of_week, name) VALUES (9001, 9001, 0, 'Lunch');
             INSERT INTO meal_items (meal_id, ingredient_id, quantity, quantity_unit)
                 VALUES (9001, 9001, 100, 'g');",
        )?)
    });
    browser
        .post("/shopping-list/generate?week=9999-12-27&weeks=4", &[])
        .await;
    let sum = write(&app, |tx| {
        let read = "SELECT SUM(total_quantity) FROM shopping_list_items";
        Ok(tx.query_row(read, [], |row| row.get::<_, f64>(0))?)
    });
    assert_eq!(sum, 100.0);
}

/// The list of [`LIST`] with two kinds of rice, one of them in the plan, and two items each of foil and
/// salt; gives its address.
async fn with_rows(app: &App, browser: &mut Browser<'_>) -> String {
    write(app, |tx| {
        Ok(tx.execute_batch(
            "INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100, carbs_per_100,
                 fat_per_100, created_by) VALUES
                 (9001, 'local', 'Rice', 'g', 350, 7, 78, 1, 1), (9002, 'local', 'Brown rice', 'g', 350, 7, 78, 1, 1);
             INSERT INTO weekly_plans (id, user_id, week_start) VALUES (9001, 1, '2026-11-02');
             INSERT INTO meals (id, weekly_plan_id, day_of_week, name) VALUES (9001, 9001, 1, 'Lunch');
             INSERT INTO meal_items (meal_id, ingredient_id, quantity, quantity_unit) VALUES
                 (9001, 9001, 80.1, 'g'), (9001, 9002, 40.2, 'g');",
        )?)
    });
    let add = opened(browser).await;
    for (name, quantity) in [("Foil", "0.1"), ("Foil", "0.2"), ("Salt", "3")] {
        let item = [("description", name), ("quantity", quantity)];
        assert_eq!(browser.post(&add, &item).await.status, 303);
    }
    add.split("/user-items").next().unwrap().to_owned()
}

/// What a merge changes, without the ids it gives anew.
fn rows(app: &App) -> Vec<String> {
    write(app, |tx| {
        let sql = "SELECT 'plan ' || ingredient_id || ' ' || quantity FROM meal_items
             UNION ALL SELECT 'row ' || ingredient_id || ' ' || total_quantity FROM shopping_list_items
             UNION ALL SELECT 'item ' || description || ' ' || quantity || ' ' || quantity_text FROM shopping_user_items
             UNION ALL SELECT 'merge ' || from_ingredient_id FROM shopping_list_merges ORDER BY 1";
        let mut rows = tx.prepare(sql)?;
        let rows = rows.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    })
}

/// The undo sent twice at once: whatever the two rows are, one of the two finds the merge.
#[tokio::test]
async fn an_undo_sent_twice() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let list = with_rows(&app, &mut browser).await;
    let before = rows(&app);
    let (merge, undo) = (format!("{list}/merge"), format!("{list}/merge/undo"));
    let refused = i18n::t(Lang::En, "shopping.flash.undo_invalid");
    // In this order: the item that comes back has another id.
    for (keep, drop) in [("i9001", "i9002"), ("u1", "u2"), ("i9001", "u3")] {
        let pair = format!("{drop} into {keep}");
        let fields = [("keep", keep), ("drop", drop)];
        assert_eq!(browser.post(&merge, &fields).await.status, 303);
        assert_ne!(rows(&app), before, "{pair}");
        let mut again = Browser::new(&app);
        again.cookies = browser.cookies.clone();
        let (a, b) = tokio::join!(browser.post(&undo, &[]), again.post(&undo, &[]));
        assert_eq!((a.status, b.status), (303, 303));
        assert_eq!(rows(&app), before, "{pair}");
        assert!(browser.get(LIST).await.body.contains(&refused), "{pair}");
    }
}

/// It is offered once, to the next page, and only in its list; it can be undone for three minutes.
#[tokio::test]
async fn how_long_a_merge_can_be_undone() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let list = with_rows(&app, &mut browser).await;
    let before = rows(&app);
    let (merge, undo) = (format!("{list}/merge"), format!("{list}/merge/undo"));
    let toast = "toast-undo";
    let fields = [("keep", "i9001"), ("drop", "i9002")];
    browser.post(&merge, &fields).await;
    let merged = rows(&app);

    let other = "/shopping-list?week=2026-11-09";
    assert!(!browser.get(other).await.body.contains(toast));
    browser.extra = Some(("x-shop-refresh", "1".into()));
    assert!(!browser.get(LIST).await.body.contains(toast));
    browser.extra = None;
    assert!(browser.get(LIST).await.body.contains(toast));
    assert!(!browser.get(LIST).await.body.contains(toast));

    let elsewhere = "/shopping-list/9999/merge/undo";
    assert_eq!(browser.post(elsewhere, &[]).await.status, 303);
    assert_eq!(rows(&app), merged);
    browser.post(&undo, &[]).await;
    assert_eq!(rows(&app), before);

    browser.post(&merge, &fields).await;
    write(&app, |tx| {
        let old = r#"UPDATE user_sessions SET data = json_set(data, '$.shop_merge',
            json_set(data ->> '$.shop_merge', '$.at', (data ->> '$.shop_merge' ->> '$.at') - 181))"#;
        Ok(tx.execute(old, []).map(drop)?)
    });
    assert!(!browser.get(LIST).await.body.contains(toast));
    browser.post(&undo, &[]).await;
    assert_eq!(rows(&app), merged);
}

/// Of two answers the second is wrong: the first is not saved either.
#[tokio::test]
async fn a_check_before_shopping_is_saved_whole() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let list = with_rows(&app, &mut browser).await;
    let before = rows(&app);
    let check = format!("{list}/precheck?week=2026-11-02");
    let mut fields = vec![
        ("row", "i9001"),
        ("st-i9001", "some"),
        ("have-i9001", "30"),
        ("unit-i9001", "g"),
    ];
    fields.extend([
        ("row", "u1"),
        ("st-u1", "some"),
        ("have-u1", "x"),
        ("unit-u1", "g"),
    ]);
    let page = browser.post(&check, &fields).await;
    assert!(page.location.ends_with("&check=1"), "{}", page.location);
    assert_eq!(rows(&app), before);
    fields[6].1 = "0,05";
    browser.post(&check, &fields).await;
    let after = rows(&app);
    assert!(
        after.iter().any(|r| r.starts_with("row 9001 50.0")),
        "{after:?}"
    );
    assert!(
        after.contains(&"item Foil 0.05 0.05 g".to_owned()),
        "{after:?}"
    );
}

/// A copy that fails halfway leaves nothing (DV-165).
#[tokio::test]
async fn a_copy_is_saved_whole() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    with_rows(&app, &mut browser).await;
    let page = browser.get("/shopping-list?week=2026-11-09").await.body;
    let copy = format!("/shopping-list/{}/copy", id_of(&page));
    write(&app, |tx| {
        Ok(tx.execute_batch(
            "CREATE TRIGGER no_salt BEFORE INSERT ON shopping_user_items WHEN NEW.description = 'Salt'
             BEGIN SELECT RAISE(ABORT, 'no'); END",
        )?)
    });
    let both = [("item", "1"), ("item", "3")];
    assert_eq!(browser.post(&copy, &both).await.status, 500);
    assert_eq!(items(&app), 3);
    write(&app, |tx| Ok(tx.execute_batch("DROP TRIGGER no_salt")?));
    assert_eq!(browser.post(&copy, &both).await.status, 303);
    assert_eq!(items(&app), 5);
}
