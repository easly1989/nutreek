//! The recipes: what Go does otherwise, and that nobody changes those of another. The rest is in
//! `compare.py`.

use nutreek_domain::nutrition::{Macros, Unit};
use nutreek_store::recipes::{self, MAX, MAX_ITEMS, Values};
use nutreek_store::{FoodId, ingredients, weeks};

use super::account::{say, signed_in};
use super::*;

const GOOD: [(&str, &str); 2] = [("name", "Soup"), ("servings", "2")];

fn recipe(app: &App, user: UserId, name: &str, is_public: bool) -> i64 {
    let values = Values {
        name,
        description: Some("How"),
        servings: 2,
        is_public,
    };
    write(app, |tx| recipes::create(tx, user, &values))
}

fn food(app: &App, user: UserId, name: &str) -> i64 {
    let values = ingredients::Values {
        name,
        brand: None,
        unit: Unit::Gram,
        per_100: Macros::default(),
        unit_weight_g: None,
        default_quantity: None,
        micros: Default::default(),
    };
    write(app, |tx| ingredients::create_local(tx, user, &values))
}

/// Puts 100 g in a recipe, equal to another or not; the row.
fn add(app: &App, user: UserId, recipe: i64, ingredient: i64) -> i64 {
    write(app, |tx| {
        recipes::add_item(tx, user, recipe, ingredient, 100.0, "g")
    })
}

/// Every recipe and every row, whoever asks.
fn all(app: &App) -> Vec<String> {
    write(app, |tx| {
        let mut out = Vec::new();
        for sql in [
            "SELECT concat_ws('|', id, user_id, name, description, servings, is_public, is_draft, updated_at) FROM recipes ORDER BY id",
            "SELECT concat_ws('|', id, recipe_id, ingredient_id, quantity, quantity_unit) FROM recipe_ingredients ORDER BY id",
        ] {
            let mut rows = tx.prepare(sql)?;
            let rows = rows.query_map([], |r| r.get(0))?;
            out.extend(rows.collect::<Result<Vec<String>, _>>()?);
        }
        Ok(out)
    })
}

/// A public recipe of another is read and copied, and no more; any other one answers as one that is not
/// there (DV-180, DV-181).
#[tokio::test]
async fn the_recipes_of_another() {
    let (_dir, app, ada) = site(Settings::default());
    let bob = write(&app, |tx| users::create(tx, "bob@example.com", "x", "Bob"));
    let bread = food(&app, bob, "Bread");
    let [public, private, draft] = [("Public", true), ("Private", false), ("Draft", true)]
        .map(|(name, is_public)| recipe(&app, bob, name, is_public));
    let [in_public, in_private, in_draft] =
        [public, private, draft].map(|recipe| add(&app, bob, recipe, bread));
    write(&app, |tx| {
        let sql = "UPDATE recipes SET is_draft = 1 WHERE id = ?";
        Ok(tx.execute(sql, [draft])?)
    });
    let mine = recipe(&app, ada, "Mine", false);
    let row = add(&app, ada, mine, bread);

    let before = all(&app);
    let mut browser = signed_in(&app).await;
    let new = bread.to_string();
    let choice = format!("ing:{bread}");
    let one = [
        ("ingredient_id", &*new),
        ("quantity", "5"),
        ("qty_unit", "g"),
    ];
    for (recipe, item, status) in [
        (public, in_public, 403),
        (private, in_private, 404),
        (draft, in_draft, 404),
        (999, 999, 404),
    ] {
        let at = format!("/recipes/{recipe}");
        for item in [item, row] {
            for (path, form) in [
                (String::new(), &GOOD[..]),
                (String::new(), &[]), // not told that it is wrong, either
                ("/delete".into(), &[]),
                ("/items".into(), &one),
                ("/items".into(), &[]),
                (format!("/items/{item}"), &one),
                (format!("/items/{item}/delete"), &[]),
                (format!("/items/{item}/replace"), &[("choice", &choice)]),
            ] {
                let page = browser.post(&(at.clone() + &path), form).await;
                assert_eq!(page.status, status, "{at}{path}");
            }
            for path in ["replace", "replace/results"] {
                let page = browser.get(&format!("{at}/items/{item}/{path}")).await;
                assert_eq!(page.status, status, "{at} {path}");
            }
        }
        let page = browser.get(&(at.clone() + "/picker?q=bread")).await;
        assert_eq!(page.status, status, "{at}");
        let readable = if status == 403 { 200 } else { 404 };
        for path in ["", "?edit=1", "/duplicate"] {
            let page = browser.get(&(at.clone() + path)).await;
            assert_eq!(page.status, readable, "{at}{path}");
            assert!(!page.body.contains("data-qty-editor"));
        }
        let copy = browser.post(&(at + "/duplicate"), &[]).await;
        assert_eq!(copy.status, readable);
    }
    let ids = [public, private, draft].map(|id| id.to_string());
    let ids: Vec<_> = ids.iter().map(|id| ("recipe_id", &**id)).collect();
    browser.post("/recipes/bulk-delete", &ids).await;
    let list = browser.get("/recipes?f=others").await.body;
    assert!(list.contains(&say("recipes.flash.none_deleted")));
    assert!(list.contains("Public") && !list.contains("Private") && !list.contains("Draft"));
    assert_eq!(all(&app), before);

    // A row that is of another recipe of the user, or of nobody, is in none of theirs (DV-182).
    let second = recipe(&app, ada, "Second", false);
    let before = all(&app);
    for item in [row, in_public, 999] {
        let at = format!("/recipes/{second}/items/{item}");
        for (path, form) in [
            ("", &one[..]),
            ("", &[]),
            ("/delete", &[]),
            ("/replace", &[("choice", &choice)]),
            ("/replace", &[]),
        ] {
            let page = browser.post(&(at.clone() + path), form).await;
            assert_eq!(page.status, 404, "{at}{path}");
        }
    }
    assert_eq!(all(&app), before);
}

/// What is refused after it was written is taken back, with the product imported for it (DV-187).
#[tokio::test]
async fn a_refused_change_leaves_nothing() {
    let (_dir, app, ada) = site(Settings::default());
    let [bread, oil] = ["Bread", "Oil"].map(|name| food(&app, ada, name));
    let first = recipe(&app, ada, "First", false);
    add(&app, ada, first, bread);
    let other = recipe(&app, ada, "Other", false);
    add(&app, ada, other, bread);
    let row = add(&app, ada, other, oil);
    let third = recipe(&app, ada, "Third", false);
    let only = add(&app, ada, third, oil);
    let empty = recipe(&app, ada, "Empty", false);
    write(&app, |tx| {
        Ok(tx.execute_batch(
            "INSERT INTO off_products (barcode, product_name, brands, quantity, kcal_per_100, protein_per_100,
                 carbs_per_100, fat_per_100, has_full_nutrients, updated_at, image_url)
             VALUES ('8000000000019', 'Soup', '', '', 60, 3, 9, 1, 1, 0, '')",
        )?)
    });

    let mut browser = signed_in(&app).await;
    let before = all(&app);
    let [bread, oil] = [bread, oil].map(|id| id.to_string());
    let add_bread = [
        ("ingredient_id", &*bread),
        ("quantity", "100"),
        ("qty_unit", "g"),
    ];
    let gone = [
        ("ingredient_id", "999"),
        ("quantity", "100"),
        ("qty_unit", "g"),
    ];
    let product = [("barcode", "8000000000019"), ("quantity", "0")];
    let no_unit = [
        ("barcode", "8000000000019"),
        ("quantity", "10"),
        ("qty_unit", "kg"),
    ];
    let count = |app| {
        write(app, |tx| {
            let sql = "SELECT count(*) FROM ingredients";
            Ok(tx.query_row(sql, [], |r| r.get::<_, i64>(0))?)
        })
    };
    let kept = count(&app);
    let to_bread = format!("ing:{bread}");
    for (path, form, said) in [
        (
            format!("/recipes/{empty}/items"),
            &add_bread[..],
            "identical_on_add",
        ),
        (
            format!("/recipes/{other}/items/{row}/delete"),
            &[],
            "identical_on_remove",
        ),
        (
            format!("/recipes/{empty}/items"),
            &gone,
            "select_ingredient",
        ),
        (format!("/recipes/{empty}/items"), &product, "quantity"),
        // Go looks at the unit last, when the product is an ingredient already.
        (format!("/recipes/{empty}/items"), &no_unit, "quantity"),
    ] {
        let page = browser.post(&path, form).await;
        assert_eq!(page.status, 422, "{path}");
        let said = i18n::fill(
            Lang::En,
            &format!("recipes.error.{said}"),
            &[("Other", "First")],
        );
        assert!(page.body.contains(&said), "{said}");
    }
    let replace = format!("/recipes/{third}/items/{only}/replace");
    let page = browser.post(&replace, &[("choice", &to_bread)]).await;
    assert_eq!(page.status, 422);
    let edit = format!("/recipes/{third}/items/{only}");
    let page = browser
        .post(&edit, &[("quantity", "x,1"), ("qty_unit", "g")])
        .await;
    assert_eq!(page.status, 422);
    assert!(page.body.contains("value=\"x,1\" autofocus"));
    assert_eq!((all(&app), count(&app)), (before.clone(), kept));

    // Nothing the app knows refuses a new product in the place of a row: here the database does.
    let fail = "CREATE TRIGGER fail BEFORE UPDATE ON recipe_ingredients
                BEGIN SELECT raise(ABORT, 'no'); END";
    write(&app, |tx| Ok(tx.execute_batch(fail)?));
    let choice = [("choice", "off:8000000000019")];
    assert_eq!(browser.post(&replace, &choice).await.status, 500);
    assert_eq!((all(&app), count(&app)), (before, kept));
    write(&app, |tx| Ok(tx.execute_batch("DROP TRIGGER fail")?));

    // A full recipe takes no more, and the product is not kept for it.
    write(&app, |tx| {
        for _ in 0..MAX_ITEMS {
            recipes::add_item(tx, ada, empty, oil.parse().unwrap(), 1.0, "g")?;
        }
        Ok(())
    });
    let product = [("barcode", "8000000000019"), ("quantity", "10")];
    let page = browser
        .post(&format!("/recipes/{empty}/items"), &product)
        .await;
    assert_eq!(page.status, 422);
    assert!(
        page.body
            .contains("A recipe holds at most 200 ingredients.")
    );
    assert_eq!(count(&app), kept);
    let page = browser
        .post(&format!("/recipes/{third}/items"), &product)
        .await;
    assert_eq!((page.status, count(&app)), (303, kept + 1));
}

/// The servings, and how many recipes (DV-184); a refusal keeps what was typed (DV-185).
#[tokio::test]
async fn the_limits_and_what_was_typed() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let form = |name, servings| [("name", name), ("servings", servings), ("is_public", "on")];
    let made = browser.post("/recipes", &form("Most", "1000")).await;
    assert_eq!(made.status, 303);
    for path in ["/recipes", &made.location] {
        let page = browser.post(path, &form("<b>\"&'", "1001")).await;
        assert_eq!(page.status, 422);
        assert!(page.body.contains("Servings: at most 1000."));
        assert!(page.body.contains("value=\"1001\""));
        assert!(page.body.contains("value=\"&#60;b&#62;&#34;&#38;&#39;\""));
        assert!(!page.body.contains("<b>\"&"));
    }
    let page = browser.post("/quick/recipe", &form("Quick", "1001")).await;
    assert!(page.body.contains("Servings: at most 1000."));

    write(&app, |tx| {
        let sql = "INSERT INTO recipes (user_id, name)
                   WITH RECURSIVE n(i) AS (SELECT 2 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
                   SELECT ?1, 'n' || i FROM n";
        Ok(tx.execute(sql, [ada.get(), MAX])?)
    });
    let copy = made.location + "/duplicate";
    for (path, form) in [
        ("/recipes", &form("More", "1")[..]),
        ("/quick/recipe", &form("More", "1")),
        (&copy, &[("new_name", "More")]),
    ] {
        let page = browser.post(path, form).await;
        assert!(
            page.body.contains("You already have 2000 recipes"),
            "{path}"
        );
    }
    assert_eq!(write(&app, |tx| recipes::count(tx, ada)), MAX);
}

/// The message of a deletion counts what went with the recipes of the user (DV-183).
#[tokio::test]
async fn many_deleted() {
    let (_dir, app, ada) = site(Settings::default());
    let bob = write(&app, |tx| users::create(tx, "bob@example.com", "x", "Bob"));
    let theirs = recipe(&app, bob, "Theirs", true);
    let mine = [
        recipe(&app, ada, "One", false),
        recipe(&app, ada, "Two", true),
    ];
    write(&app, |tx| {
        for user in [ada, bob] {
            let week = weeks::open(tx, user, jiff::civil::date(2026, 12, 21))?.id;
            let meal = weeks::add_meal(tx, user, week, 0, "Lunch", "", "")?;
            for recipe in [theirs, mine[1]] {
                weeks::add_item(tx, user, meal, FoodId::Recipe(recipe), 1.0, "")?;
            }
        }
        Ok(())
    });
    let mut browser = signed_in(&app).await;
    let ids = [theirs, mine[0], mine[1], mine[1]].map(|id| id.to_string());
    let ids: Vec<_> = ids.iter().map(|id| ("recipe_id", &**id)).collect();
    browser.post("/recipes/bulk-delete", &ids).await;
    let list = browser.get("/recipes").await.body;
    assert!(list.contains("2 recipes deleted. Removed 2 entries in the weekly plans."));
    assert_eq!(write(&app, |tx| recipes::count(tx, bob)), 1);
}

/// A form that is not read whole, and a session that ends while a change waits (DV-186).
#[tokio::test]
async fn not_read_whole_and_no_session() {
    let (_dir, app, ada) = site(Settings::default());
    let soup = recipe(&app, ada, "Soup", false);
    let before = all(&app);
    let mut browser = signed_in(&app).await;
    let token = url_query(&browser.form_token().await);
    let form = format!("csrf_token={token}&name=New&servings=1&description=%G1");
    for path in ["/recipes".to_owned(), format!("/recipes/{soup}")] {
        assert_eq!(browser.send("POST", &path, &form).await.status, 400);
    }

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
    let page = browser.post(&format!("/recipes/{soup}/delete"), &[]).await;
    meanwhile.await.unwrap().unwrap();
    assert_eq!((page.status, &*page.location), (303, "/login"));
    assert_eq!(all(&app), before);
}
