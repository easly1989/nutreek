//! The library of ingredients: what Go does otherwise. The rest is in `compare.py`.

use nutreek_store::{categories, ingredients};

use super::account::{say, signed_in};
use super::*;

const GOOD: [(&str, &str); 6] = [
    ("name", "Farro"),
    ("unit", "g"),
    ("kcal", "335"),
    ("protein", "15"),
    ("carbs", "67"),
    ("fat", "2,5"),
];

fn count(app: &App, sql: &str) -> i64 {
    write(app, |tx| Ok(tx.query_row(sql, [], |row| row.get(0))?))
}

async fn saved_under(browser: &mut Browser<'_>, path: &str, form: &[(&str, &str)]) -> i64 {
    assert_eq!(browser.post(path, form).await.status, 303);
    count(browser.app, "SELECT max(id) FROM ingredients")
}

/// With no owner in the settings, an ingredient without an author is everybody's.
#[tokio::test]
async fn one_of_nobody() {
    for (owner, may) in [
        ("", true),
        ("boss@example.com", false),
        ("ada@example.com", true),
    ] {
        let owner_email = owner.into();
        let (_dir, app, _) = site(Settings {
            owner_email,
            ..Settings::default()
        });
        let mut browser = signed_in(&app).await;
        let id = saved_under(&mut browser, "/ingredients", &GOOD).await;
        write(&app, |tx| {
            let sql = "UPDATE ingredients SET created_by = NULL, name = 'Old'";
            Ok(tx.execute(sql, [])?)
        });
        saved_under(&mut browser, &format!("/ingredients/{id}"), &GOOD).await;
        let changed = "SELECT count(*) FROM ingredients WHERE name = 'Farro'";
        assert_eq!(count(&app, changed), i64::from(may), "{owner}");
    }
}

/// Go looks for the filters in the first twenty matches only (DV-173).
#[tokio::test]
async fn a_filter_and_a_text() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let shelf = write(&app, |tx| categories::create(tx, ada, "Shelf")).to_string();
    for i in 0..25 {
        let mut form = GOOD.to_vec();
        let name = format!("Farro {i:02}");
        form[0].1 = &name;
        if i == 24 {
            form.extend([("category_id", &*shelf), ("allergen_ids", "1")]);
        }
        saved_under(&mut browser, "/ingredients", &form).await;
    }
    for filter in [format!("category={shelf}"), "allergen=1".to_owned()] {
        let page = browser.get(&format!("/ingredients?q=farro&{filter}")).await;
        assert!(page.body.contains("Farro 24"), "{filter}");
        assert!(!page.body.contains("Farro 00"), "{filter}");
    }
}

/// A form that is not read whole would take away what it does not name (DV-174).
#[tokio::test]
async fn a_form_not_read_whole() {
    let (_dir, app, _) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let mut form = GOOD.to_vec();
    form.push(("allergen_ids", "1"));
    let id = saved_under(&mut browser, "/ingredients", &form).await;
    let token = url_query(&browser.form_token().await);
    let form = format!(
        "csrf_token={token}&name=New&unit=g&kcal=1&protein=1&carbs=1&fat=1&allergen_ids=%G1"
    );
    for path in ["/ingredients".to_owned(), format!("/ingredients/{id}")] {
        assert_eq!(browser.send("POST", &path, &form).await.status, 400);
    }
    let kept = "SELECT count(*) FROM ingredients i JOIN ingredient_allergens a
                ON a.ingredient_id = i.id WHERE i.name = 'Farro'";
    assert_eq!(count(&app, kept), 1);
    assert_eq!(count(&app, "SELECT count(*) FROM ingredients"), 1);

    // A multipart body names no field: no category is made, and there is nothing to move to.
    let other = saved_under(&mut browser, "/ingredients", &GOOD).await;
    browser.extra = Some(("x-csrf-token", browser.form_token().await));
    for (path, name, value, to, said) in [
        (
            "/ingredients/categories".to_owned(),
            "name",
            "Shelf".to_owned(),
            "/ingredients".to_owned(),
            "ingredients.flash.category_invalid",
        ),
        (
            format!("/ingredients/{id}/move"),
            "into",
            other.to_string(),
            format!("/ingredients/{id}/edit"),
            "ingredients.move.invalid",
        ),
    ] {
        let kind = ("content-type", "multipart/form-data; boundary=b");
        let body = format!(
            "--b\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n--b--\r\n"
        );
        let page = browser.send_with("POST", &path, kind, &body).await;
        assert_eq!((page.status, &page.location), (303, &to), "{path}");
        assert!(browser.get(&to).await.body.contains(&say(said)), "{path}");
    }
    assert_eq!(count(&app, "SELECT count(*) FROM ingredient_categories"), 0);
}

/// An account makes no more than so many, from the library or from the picker (DV-193).
#[tokio::test]
async fn not_without_end() {
    let (_dir, app, ada) = site(Settings::default());
    let bob = write(&app, |tx| users::create(tx, "bob@example.com", "x", "Bob"));
    let mut browser = signed_in(&app).await;
    let add = |user: UserId, source: &str, many: i64| {
        let sql = "INSERT INTO ingredients (source, name, unit, kcal_per_100, protein_per_100,
                       carbs_per_100, fat_per_100, created_by)
                   WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?3)
                   SELECT ?2, 'n' || i, 'g', 1, 1, 1, 1, ?1 FROM n";
        let values = (user.get(), source.to_owned(), many);
        write(&app, move |tx| Ok(tx.execute(sql, values)?));
    };
    // Those of others and those imported do not count.
    add(bob, "local", 10);
    add(ada, "openfoodfacts", 10);
    add(ada, "local", ingredients::MAX_LOCAL - 1);
    saved_under(&mut browser, "/ingredients", &GOOD).await;
    let all = count(&app, "SELECT count(*) FROM ingredients");
    for (path, status) in [("/ingredients", 422), ("/quick/ingredient", 200)] {
        let page = browser.post(path, &GOOD).await;
        assert_eq!(page.status, status, "{path}");
        assert!(page.body.contains("You already have 5000 ingredients"));
        assert!(page.body.contains("value=\"Farro\""), "{path}");
    }
    assert_eq!(count(&app, "SELECT count(*) FROM ingredients"), all);
}

/// A change that waits for the database is not made once the session ended (DV-174).
#[tokio::test]
async fn the_session_ends_meanwhile() {
    let (_dir, app, _) = site(Settings::default());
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
    let page = browser.post("/ingredients", &GOOD).await;
    meanwhile.await.unwrap().unwrap();
    assert_eq!((page.status, &*page.location), (303, "/login"));
    assert_eq!(count(&app, "SELECT count(*) FROM ingredients"), 0);
}

/// Letters and not bytes (DV-175), and not without end (DV-176).
#[tokio::test]
async fn the_categories() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let path = "/ingredients/categories";
    for (name, said) in [
        ("è".repeat(100), "category_created"),
        ("è".repeat(101), "category_invalid"),
    ] {
        browser.post(path, &[("name", &name)]).await;
        let list = browser.get("/ingredients").await.body;
        assert!(list.contains(&say(&format!("ingredients.flash.{said}"))));
    }
    write(&app, |tx| {
        for i in 1..categories::MAX {
            categories::create(tx, ada, &i.to_string())?;
        }
        Ok(())
    });
    browser.post(path, &[("name", "One more")]).await;
    let list = browser.get("/ingredients").await.body;
    assert!(list.contains("You can have at most 200 categories."));
    let have = count(&app, "SELECT count(*) FROM ingredient_categories");
    assert_eq!(have, categories::MAX as i64);
}

/// The page manages the categories of who is signed in, in a dialog (DV-203).
#[tokio::test]
async fn the_dialog_of_the_categories() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let page = browser.get("/ingredients").await.body;
    assert!(page.contains("data-sheet=\"ing-categories\""));
    assert!(page.contains(&say("ingredients.categories.empty")));
    let id = write(&app, |tx| categories::create(tx, ada, "Pantry <&>"));
    let page = browser.get("/ingredients").await.body;
    assert!(!page.contains(&say("ingredients.categories.empty")));
    assert!(page.contains(">Pantry &#60;&#38;&#62;</span>") && !page.contains("Pantry <&>"));
    let dialog = page.split_once("<dialog id=\"ing-categories\"").unwrap().1;
    let dialog = dialog.split_once("</dialog>").unwrap().0;
    // The one that adds, then that of the category.
    let forms: Vec<_> = dialog.split("<form method=\"post\" ").skip(1).collect();
    let delete = format!("action=\"/ingredients/categories/{id}/delete\"");
    assert_eq!(forms.len(), 2);
    assert!(forms[0].starts_with("action=\"/ingredients/categories\""));
    assert!(forms[0].contains(" name=\"name\""));
    assert!(forms[1].starts_with(&delete));
    for form in forms {
        let form = form.split_once("</form>").unwrap().0;
        assert!(form.contains("name=\"csrf_token\" value=\""));
    }
}
