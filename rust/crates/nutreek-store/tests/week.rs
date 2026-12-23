//! The store on a database made by the Go migrations.

use std::{fs, path::Path};

use jiff::civil::date;
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::Food;
use nutreek_store::{Error, Store};
use rusqlite::Connection;

/// Runs the "up" half of every goose migration, in order.
fn migrated(path: &Path) -> Connection {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../internal/db/migrations");
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().path())
        .filter(|f| f.extension().is_some_and(|e| e == "sql"))
        .collect();
    files.sort();
    let conn = Connection::open(path).unwrap();
    for file in files {
        let sql = fs::read_to_string(&file).unwrap();
        let up = sql.split("-- +goose Down").next().unwrap();
        conn.execute_batch(up)
            .unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    }
    conn
}

fn user(id: i64) -> UserId {
    UserId::new(id).unwrap()
}

#[test]
fn reads_a_week_and_refuses_bad_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nutreek.db");
    let db = migrated(&path);
    db.execute_batch(
        "INSERT INTO users (id, email, password_hash, display_name, locale, target_kcal)
           VALUES (7, 'a@example.com', '', 'Ada', 'en', 2000), (8, 'b@example.com', '', 'Bob', 'it', NULL);
         INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100, unit_weight_g)
           VALUES (1, 'local', 'Egg', 'g', 143, 12.6, 0.7, 9.5, 60);
         INSERT INTO recipes (id, user_id, name, servings) VALUES (1, 7, 'Omelette', 2);
         INSERT INTO recipe_ingredients (recipe_id, ingredient_id, quantity, quantity_unit) VALUES (1, 1, 4, 'pz');
         INSERT INTO weekly_plans (id, user_id, week_start) VALUES (1, 7, '2026-12-21');
         INSERT INTO meals (id, weekly_plan_id, day_of_week, name) VALUES (1, 1, 2, 'Lunch');
         INSERT INTO meal_items (id, meal_id, ingredient_id, quantity, quantity_unit, sort_order) VALUES (1, 1, 1, 2, 'pz', 1);
         INSERT INTO meal_items (id, meal_id, recipe_id, quantity, sort_order) VALUES (2, 1, 1, 1, 0);
         INSERT INTO water_logs (user_id, logged_at, amount_ml) VALUES (7, '2026-12-23', 250), (7, '2026-12-23', 500);",
    )
    .unwrap();

    let store = Store::open(&path).unwrap();
    let monday = date(2026, 12, 21);
    let week = store.week(user(7), monday).unwrap();
    assert_eq!(week.user.targets.kcal, Some(2000.0));
    assert_eq!(week.water_ml, [0, 0, 750, 0, 0, 0, 0]);
    let items = &week.meals[2][0].items;
    assert!(matches!(&items[0].food, Food::Recipe { recipe, .. } if recipe.name == "Omelette"));
    // Two eggs either way: half of a recipe of four, or two pieces.
    assert_eq!(items[0].macros().kcal, items[1].macros().kcal);

    // Another user, or a week without a plan: nothing is shown, and nothing is written.
    for (id, monday) in [(8, monday), (7, date(2026, 12, 14))] {
        let got = store.week(user(id), monday);
        assert!(matches!(got, Err(Error::NotInTheSkeleton(_))), "{got:?}");
    }

    db.execute_batch("UPDATE ingredients SET kcal_per_100 = 9e999")
        .unwrap();
    assert!(matches!(store.week(user(7), monday), Err(Error::Db(_))));
}
