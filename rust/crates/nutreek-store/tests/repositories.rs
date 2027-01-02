//! What the functions of each module do; `tenants.rs` has who may call them. The cases are those of
//! the tests of internal/db.

mod common;

use std::cell::Cell;

use common::{accounts, food, fresh, why};
use jiff::civil::{Date, date};
use jiff::{SignedDuration, Timestamp};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition;
use nutreek_store::notifications::{Kind, Reminder};
use nutreek_store::shopping::{Flag, Have, NewItem, Quantity, RowId, RowKey, UserItem};
use nutreek_store::stores::{Product, Source, SourceKey};
use nutreek_store::*;
use rusqlite::Connection;
use rusqlite::trace::{TraceEvent, TraceEventCodes};

const MONDAY: Date = date(2026, 12, 21);
const G: fn(i64) -> FoodId = FoodId::Ingredient;

fn recipe(tx: &Write<'_>, u: UserId, name: &str, is_public: bool) -> Result<i64> {
    recipes::create(
        tx,
        u,
        &recipes::Values {
            name,
            description: Some("how"),
            servings: 2,
            is_public,
        },
    )
}

fn number(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0))
        .unwrap_or_else(|e| panic!("{sql}: {e}"))
}

/// Runs a test in a transaction on a new database with two accounts.
fn run(test: impl FnOnce(&Write<'_>, UserId, UserId) -> Result<()>) {
    let (_dir, db) = fresh();
    let (alice, bob) = accounts(&db);
    db.write_blocking(|tx| test(tx, alice, bob)).unwrap();
}

#[test]
fn accounts_have_one_address() {
    run(|tx, alice, _| {
        // DV-06: without spaces around, in lower case, accents too.
        let id = users::create(tx, " \u{c0}DA@X.example ", "h", "Ada")?;
        assert_eq!(users::by_email(tx, "\u{e0}da@x.EXAMPLE")?.id, id.get());
        let twice = users::create(tx, "Alice@X.example", "h", "A");
        assert!(matches!(twice, Err(Error::Taken(What::Email))));

        let mut p = users::Profile {
            weight_kg: Some(70.5),
            ..Default::default()
        };
        p.targets.kcal = Some(2000.0);
        users::update_profile(tx, alice, &p, Some(1500))?;
        users::update_profile(tx, alice, &p, None)?;
        users::set_setting(tx, alice, users::Setting::KeepAwake, true)?;
        users::set_onboarded(tx, alice, true)?;
        let u = users::get(tx, alice)?;
        assert_eq!((u.water_target_ml, u.profile.weight_kg), (1500, Some(70.5)));
        assert!(u.keep_awake && u.onboarding_completed_at.is_some());

        users::delete(tx, id)?;
        assert!(matches!(
            users::get(tx, id),
            Err(Error::NotFound(What::User))
        ));
        let gone = users::set_locale(tx, id, "it");
        assert!(matches!(gone, Err(Error::NotFound(What::User))));
        Ok(())
    });
}

/// DV-80.
#[test]
fn the_id_of_a_deleted_account_is_not_given_again() {
    run(|tx, _, bob| {
        users::delete(tx, bob)?;
        let carol = users::create(tx, "carol@x.example", "h", "Carol")?;
        assert_eq!(carol.get(), bob.get() + 1);

        // As Go may give it: the account can be deleted like any other.
        let sql =
            "INSERT INTO users (id, email, password_hash, display_name) VALUES (?, 'b', 'h', 'B')";
        tx.execute(sql, [bob.get()])?;
        users::delete(tx, bob)?;
        users::delete(tx, carol)?;
        let dora = users::create(tx, "dora@x.example", "h", "Dora")?;
        assert_eq!(dora.get(), carol.get() + 1);
        Ok(())
    });
}

/// DV-04: what other accounts use stays, and is theirs.
#[test]
fn deleting_an_account_keeps_what_others_use() {
    run(|tx, alice, bob| {
        let shared = food(tx, alice, "Shared", None)?;
        let unused = food(tx, alice, "Unused", None)?;
        let soup = recipe(tx, alice, "Soup", true)?;
        recipes::add_item(tx, alice, soup, shared, 100.0, "g")?;
        recipes::set_photo(tx, alice, soup, b"photo", b"thumb")?;
        recipe(tx, bob, "Soup", false)?;
        let pie = recipe(tx, alice, "Pie", true)?;
        recipes::set_photo(tx, alice, pie, b"photo", b"thumb")?;

        let week = weeks::open(tx, bob, MONDAY)?.id;
        let meal = weeks::add_meal(tx, bob, week, 0, "Lunch", "", "")?;
        weeks::add_item(tx, bob, meal, FoodId::Recipe(soup), 1.0, "")?;
        weeks::add_cheat(tx, bob, meal, FoodId::Recipe(soup), 1.0)?;
        let plan = nutrition_plans::active(tx, bob)?.id;
        let lunch = nutrition_plans::add_meal(tx, bob, plan, "Lunch")?;
        let main = nutrition_plans::add_variation(tx, bob, plan, lunch, None)?;
        nutrition_plans::add_item(tx, bob, plan, main, FoodId::Recipe(pie), 1.0, "g")?;
        // Private now: Bob still has it in his plan.
        let v = recipes::Values {
            name: "Pie",
            description: Some("how"),
            servings: 2,
            is_public: false,
        };
        recipes::update(tx, alice, pie, &v)?;
        // And Alice uses her own.
        let hers = nutrition_plans::active(tx, alice)?.id;
        let lunch = nutrition_plans::add_meal(tx, alice, hers, "Lunch")?;
        let main = nutrition_plans::add_variation(tx, alice, hers, lunch, None)?;
        nutrition_plans::add_item(tx, alice, hers, main, FoodId::Recipe(soup), 1.0, "g")?;

        users::delete(tx, alice)?;
        assert!(ingredients::get(tx, unused).is_err());
        assert_eq!(ingredients::get(tx, shared)?.created_by, None);
        let mut names: Vec<_> = recipes::list(tx, bob)?
            .into_iter()
            .map(|r| (r.name, r.id))
            .collect();
        names.sort();
        let [(pie_name, pie), (soup_name, _), (copy_name, copy)] = &names[..] else {
            panic!("{names:?}");
        };
        assert_eq!(
            [pie_name, soup_name, copy_name],
            ["Pie", "Soup", "Soup (2)"]
        );
        let copy = recipes::get(tx, bob, *copy)?;
        assert_eq!((copy.items.len(), copy.recipe.is_public), (1, false));
        assert_eq!(copy.recipe.description.as_deref(), Some("how"));
        recipes::photo(tx, bob, copy.recipe.id, true)?;
        // He could not read these of a private one.
        assert_eq!(recipes::get(tx, bob, *pie)?.recipe.description, None);
        assert!(recipes::photo(tx, bob, *pie, true).is_err());

        let items = &weeks::load(tx, bob, week)?[0][0];
        for item in items.items.iter().chain(&items.cheats) {
            let nutrition::Food::Recipe { recipe, .. } = &item.food else {
                panic!("the row lost its recipe");
            };
            assert_eq!(recipe.id, copy.recipe.id);
        }
        assert_eq!(
            number(tx, "SELECT count(*) FROM pragma_foreign_key_check"),
            0
        );
        Ok(())
    });
}

#[test]
fn a_total_past_every_number_leaves_the_other_recipes_theirs() {
    run(|tx, alice, _| {
        let bread = food(tx, alice, "Bread", None)?;
        let usual = recipe(tx, alice, "Usual", false)?;
        recipes::add_item(tx, alice, usual, bread, 100.0, "g")?;
        // Numbers that Go may have stored: each is one, their product is not (DV-151).
        let huge = recipe(tx, alice, "Huge", false)?;
        let dense = food(tx, alice, "Dense", None)?;
        tx.execute(
            "UPDATE ingredients SET kcal_per_100 = 1e308 WHERE id = ?",
            [dense],
        )?;
        recipes::add_item(tx, alice, huge, dense, 1e5, "g")?;
        let totals = recipes::per_serving(tx, alice)?;
        assert!(!totals.contains_key(&huge));
        assert_eq!(totals[&usual].kcal, 50.0);
        Ok(())
    });
}

#[test]
fn recipes_are_private_public_or_drafts() {
    run(|tx, alice, bob| {
        let bread = food(tx, alice, "Bread", None)?;
        let egg = food(tx, alice, "Egg", Some(50.0))?;
        let private = recipe(tx, alice, "Private", false)?;
        let public = recipe(tx, alice, " Public ", true)?;
        assert_eq!(recipes::list(tx, bob)?.len(), 1);
        assert_eq!(recipes::list(tx, alice)?.len(), 2);
        assert_eq!(recipes::get(tx, bob, public)?.author, "Alice");
        assert!(matches!(
            recipes::get(tx, bob, private),
            Err(Error::NotFound(What::Recipe))
        ));
        assert!(matches!(
            recipes::get(tx, bob, 99),
            Err(Error::NotFound(What::Recipe))
        ));
        let hijack = recipes::delete(tx, bob, public);
        assert!(matches!(hijack, Err(Error::Forbidden(What::Recipe))));

        // One name for each user, in any case.
        let twice = recipe(tx, alice, "PUBLIC", false);
        assert!(matches!(twice, Err(Error::Taken(What::Recipe))));
        recipe(tx, bob, "Public", false)?;
        assert!(recipes::name_exists(tx, alice, "public", None)?);
        assert!(!recipes::name_exists(tx, alice, "public", Some(public))?);

        // Two eggs are 100 g; half of it is a serving.
        recipes::add_item(tx, alice, public, egg, 2.0, "pz")?;
        let item = recipes::add_item(tx, alice, public, bread, 100.0, "g")?;
        assert_eq!(recipes::per_serving(tx, bob)?[&public].kcal, 100.0);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(recipes::add_item(tx, alice, public, egg, bad, "g").is_err());
        }

        // The same content, in another order.
        let content = [(bread, 100.0004, false), (egg, 2.0, true)];
        let same = |c: &[_], except| recipes::same_content(tx, alice, c, except);
        assert_eq!(same(&content, None)?.as_deref(), Some("Public"));
        assert_eq!(same(&content, Some(public))?, None);
        assert_eq!(same(&content[..1], None)?, None);
        assert_eq!(
            same(&[(bread, 100.0, false), (egg, 2.0, false)], None)?,
            None
        );
        assert_eq!(same(&[], None)?, None);

        let copy = recipes::duplicate(tx, bob, public, "Mine")?;
        assert_eq!(recipes::get(tx, bob, copy)?.items.len(), 2);
        assert!(
            recipes::list(tx, bob)?.iter().all(|r| r.id != copy),
            "a draft is not listed"
        );
        // Private, though the recipe it copies is public (DV-204).
        assert!(!recipes::get(tx, bob, copy)?.recipe.is_public);
        // A draft made public is still its author's alone (DV-180): public here, or what follows
        // would pass for a private one too.
        let visible = "UPDATE recipes SET is_public = ? WHERE id = ?";
        tx.execute(visible, [1, copy])?;
        assert!(recipes::get(tx, alice, copy).is_err());
        assert!(recipes::photo_etag(tx, alice, copy).is_err());
        let as_source = recipes::duplicate(tx, bob, public, "public");
        assert!(matches!(as_source, Err(Error::Same(_))), "{as_source:?}");
        // Its author can plan a draft; it is public but nobody else can.
        let week = weeks::open(tx, bob, MONDAY)?.id;
        let meal = weeks::add_meal(tx, bob, week, 0, "Lunch", "", "")?;
        weeks::add_item(tx, bob, meal, FoodId::Recipe(copy), 1.0, "")?;
        let week = weeks::open(tx, alice, MONDAY)?.id;
        let hers = weeks::add_meal(tx, alice, week, 0, "Lunch", "", "")?;
        assert!(weeks::add_item(tx, alice, hers, FoodId::Recipe(copy), 1.0, "").is_err());
        // Kept, it stays private.
        tx.execute(visible, [0, copy])?;
        recipes::confirm_draft(tx, bob, copy)?;
        assert!(!recipes::get(tx, bob, copy)?.recipe.is_public);
        assert!(weeks::add_item(tx, alice, hers, FoodId::Recipe(copy), 1.0, "").is_err());
        assert_eq!(recipes::meal_uses(tx, bob)?[&copy], 1);

        recipes::remove_item(tx, alice, item)?;
        assert_eq!(recipes::get(tx, alice, public)?.items.len(), 1);
        assert_eq!(recipes::delete_all(tx, alice, &[private, public, copy])?, 2);
        assert_eq!(recipes::count(tx, bob)?, 2);
        Ok(())
    });
}

/// Two recipes are the same with the same rows as often, in any order, to three decimals.
#[test]
fn recipes_with_the_same_content() {
    run(|tx, alice, bob| {
        let [a, b] = [
            food(tx, alice, "A", Some(50.0))?,
            food(tx, alice, "B", None)?,
        ];
        let make = |user, name, rows: &[(i64, f64, bool)]| {
            let id = recipe(tx, user, name, true)?;
            for (ingredient, quantity, pieces) in rows {
                let unit = if *pieces { "pz" } else { "g" };
                recipes::add_item(tx, user, id, *ingredient, *quantity, unit)?;
            }
            Ok::<_, Error>(id)
        };
        make(bob, "Of another", &[(a, 7.0, false)])?;
        make(alice, "Empty", &[])?;
        let twice = make(
            alice,
            "Twice",
            &[(a, 1.0, false), (b, 2.0, false), (a, 1.0, false)],
        )?;
        make(
            alice,
            "Later",
            &[(a, 1.0, false), (a, 1.0, false), (b, 2.0, false)],
        )?;
        make(alice, "Pieces", &[(a, 3.0, true), (b, 2.0, false)])?;
        make(alice, "Halves", &[(a, 0.0625, false), (b, 1.0005, false)])?;

        let same = |rows: &[_], except| recipes::same_content(tx, alice, rows, except);
        let (one, two) = ((a, 1.0, false), (b, 2.0, false));
        for (rows, name) in [
            // The oldest, whatever the order.
            (&[one, two, one][..], Some("Twice")),
            (&[two, one, one], Some("Twice")),
            (
                &[one, (a, 1.0004, false), (b, 1.9996, false)],
                Some("Twice"),
            ),
            // As often, not more and not less.
            (&[one, two], None),
            (&[one, two, two], None),
            (&[one, one, two, one], None),
            (&[one, two, (a, 1.0006, false)], None),
            (&[(a, 3.0, true), two], Some("Pieces")),
            (&[(a, 3.0, false), two], None),
            // As the number is written: 0.0625 is a tie, 1.0005 is just below one.
            (&[(a, 0.062, false), (b, 1.0, false)], Some("Halves")),
            (&[(a, 0.063, false), (b, 1.0, false)], None),
            (&[(a, 7.0, false)], None),
            (&[], None),
        ] {
            assert_eq!(same(rows, None)?.as_deref(), name, "{rows:?}");
        }
        assert_eq!(
            same(&[two, one, one], Some(twice))?.as_deref(),
            Some("Later")
        );
        Ok(())
    });
}

/// DV-05: what refuses the deletion of a recipe is shown before, without the names of others.
#[test]
fn recipes_in_use_are_held() {
    run(|tx, alice, bob| {
        let soup = recipe(tx, alice, "Soup", true)?;
        assert_eq!(recipes::holds(tx, alice, &[soup])?, []);
        for u in [alice, bob] {
            let week = weeks::open(tx, u, MONDAY)?.id;
            let meal = weeks::add_meal(tx, u, week, 2, "Lunch", "", "")?;
            weeks::add_cheat(tx, u, meal, FoodId::Recipe(soup), 1.0)?;
        }
        let holds = recipes::holds(tx, alice, &[soup])?;
        let got: Vec<_> = holds.iter().map(|h| (&*h.day, h.is_other)).collect();
        assert_eq!(got, [("2026-12-23", false), ("", true)]);
        let held = recipes::delete(tx, alice, soup);
        assert!(
            matches!(&held, Err(Error::Held(h)) if h.len() == 2),
            "{held:?}"
        );
        // One that is held keeps the others too.
        let free = recipe(tx, alice, "Free", false)?;
        assert!(recipes::delete_all(tx, alice, &[free, soup]).is_err());
        recipes::get(tx, alice, free)?;
        Ok(())
    });
}

fn names(day: &[nutrition::Meal]) -> Vec<String> {
    day.iter()
        .map(|m| format!("{}@{}-{}", m.name, m.start_time, m.end_time))
        .collect()
}

#[test]
fn weeks_are_filled_copied_and_cleared() {
    run(|tx, alice, bob| {
        let oats = food(tx, alice, "Oats", None)?;
        for (name, start, end) in [
            ("Lunch", "12:30", "13:30"),
            ("Breakfast", "07:30", ""),
            ("lunch", "13:00", ""),
        ] {
            meal_times::set(tx, alice, name, start, end)?;
        }
        for bad in ["25:00", "7:30", "", "12:3x"] {
            assert!(
                meal_times::set(tx, alice, "Dinner", bad, "").is_err(),
                "{bad}"
            );
        }
        let times = meal_times::list(tx, alice)?;
        assert_eq!(
            times.iter().map(|t| &*t.name).collect::<Vec<_>>(),
            ["Breakfast", "lunch"]
        );
        assert_eq!(meal_times::list(tx, bob)?, []);

        // Any day opens its week, once.
        let week = weeks::open(tx, alice, date(2026, 12, 27))?;
        assert_eq!(
            (week.monday, week),
            (MONDAY, weeks::open(tx, alice, MONDAY)?)
        );
        assert_eq!(weeks::find(tx, bob, MONDAY)?, None);
        let week = week.id;

        let lunch = weeks::add_meal(tx, alice, week, 0, "LUNCH", "", "")?;
        weeks::add_meal(tx, alice, week, 0, "Breakfast", "08:15", "09:00")?;
        let snack = weeks::add_meal(tx, alice, week, 0, "Snack", "", "")?;
        assert!(weeks::add_meal(tx, alice, week, 0, "X", "12:30", "12:30").is_err());
        assert!(weeks::add_meal(tx, alice, week, 7, "X", "", "").is_err());
        assert!(weeks::add_meal(tx, alice, week, 0, " ", "", "").is_err());
        let vitamin = weeks::add_reminder(tx, alice, week, 0, "Vitamin", "one", "08:00", "")?;
        assert!(weeks::add_reminder(tx, alice, week, 0, "X", "", "", "").is_err());
        assert!(
            weeks::add_reminder(tx, alice, week, 0, "X", &"n".repeat(201), "08:00", "").is_err()
        );
        let no_food = weeks::add_item(tx, alice, vitamin, G(oats), 1.0, "g");
        assert!(matches!(no_food, Err(Error::NotFound(What::Meal))));
        assert!(weeks::add_cheat(tx, alice, vitamin, G(oats), 1.0).is_err());
        assert_eq!(
            names(&weeks::load(tx, alice, week)?[0]),
            [
                "Vitamin@08:00-",
                "Breakfast@08:15-09:00",
                "LUNCH@13:00-",
                "Snack@-"
            ]
        );
        assert_eq!(weeks::set_time(tx, alice, snack, "06:00", "06:30")?, 0);
        assert_eq!(weeks::count_meals(tx, alice, week)?, 3);
        assert_eq!(weeks::meal(tx, alice, lunch)?, ("LUNCH".into(), MONDAY));
        let timed = weeks::timed_meals(tx, alice, MONDAY)?;
        assert_eq!((timed.len(), &*timed[1].note), (4, "one"));
        assert_eq!(weeks::timed_meals(tx, alice, date(2026, 12, 22))?, []);

        // A copy has the items, the variations and what the household changed, and no cheats.
        let soup = recipe(tx, alice, "Soup", false)?;
        let row = weeks::add_item(tx, alice, lunch, FoodId::Recipe(soup), 1.0, "")?;
        weeks::set_variations(tx, alice, row, &[(oats, 30.0)])?;
        let plain = weeks::add_item(tx, alice, lunch, G(oats), 40.0, "g")?;
        weeks::set_owner_skip(tx, alice, plain, true)?;
        weeks::add_cheat(tx, alice, lunch, G(oats), 5.0)?;
        let guest = household::add(tx, alice, "Guest", 1800.0)?;
        household::set_quantity(tx, alice, guest, plain, 25.0)?;
        household::set_skip(tx, alice, guest, snack, true)?;
        let next = weeks::open(tx, alice, date(2026, 12, 28))?.id;
        assert!(matches!(
            weeks::copy(tx, alice, next, week),
            Err(Error::NotEmpty)
        ));
        weeks::copy(tx, alice, week, next)?;
        assert!(matches!(
            weeks::copy(tx, alice, week, next),
            Err(Error::NotEmpty)
        ));
        let days = weeks::load(tx, alice, next)?;
        assert_eq!(names(&days[0]), names(&weeks::load(tx, alice, week)?[0]));
        let copied = days[0].iter().find(|m| m.name == "LUNCH").unwrap();
        assert_eq!((copied.items.len(), copied.cheats.len()), (2, 0));
        assert!(copied.items[1].owner_skip);
        let nutrition::Food::Recipe {
            customizations: Some(v),
            ..
        } = &copied.items[0].food
        else {
            panic!("the variations are lost");
        };
        assert_eq!((v[0].0.id, v[0].1), (oats, 30.0));
        let changes = household::changes(tx, alice, next)?;
        assert_eq!(changes.quantities[&guest][&copied.items[1].id], 25.0);
        assert_eq!(changes.skipped[&guest].len(), 1);

        weeks::clear(tx, alice, next)?;
        assert!(weeks::load(tx, alice, next)?.iter().all(Vec::is_empty));
        assert!(matches!(
            weeks::copy(tx, alice, next, week),
            Err(Error::NotEmpty)
        ));
        let third = weeks::open(tx, alice, date(2027, 1, 4))?.id;
        assert!(matches!(
            weeks::copy(tx, alice, next, third),
            Err(Error::Empty)
        ));

        // A template gives each day its meals, with the time of their name; reminders do not count.
        let usual = templates::create(tx, alice, "Usual")?;
        let every = templates::add_slot(tx, alice, usual, -1, "Breakfast")?;
        let second = templates::add_slot(tx, alice, usual, -1, "Snack")?;
        templates::add_slot(tx, alice, usual, 6, "Lunch")?;
        assert!(matches!(
            templates::reorder_slots(tx, alice, usual, -1, &[every]),
            Err(Error::ReorderMismatch)
        ));
        templates::reorder_slots(tx, alice, usual, -1, &[second, every])?;
        assert_eq!(templates::get(tx, alice, usual)?.1[0].id, second);
        weeks::apply_template(tx, alice, third, usual)?;
        let days = weeks::load(tx, alice, third)?;
        assert_eq!(names(&days[2]), ["Breakfast@07:30-", "Snack@-"]);
        assert_eq!(
            names(&days[6]),
            ["Breakfast@07:30-", "Lunch@13:00-", "Snack@-"]
        );
        // OQ-29: a template that made a week is not deleted.
        assert!(!templates::delete(tx, alice, usual)?);

        weeks::add_meals(
            tx,
            alice,
            next,
            &[weeks::NewMeal {
                day: 1,
                name: "Lunch".into(),
                sort_order: 0,
                items: vec![
                    weeks::NewItem {
                        food: FoodId::Recipe(soup),
                        quantity: 1.5,
                        unit: "pz".into(),
                    },
                    weeks::NewItem {
                        food: G(oats),
                        quantity: 2.0,
                        unit: String::new(),
                    },
                ],
            }],
        )?;
        let meal = &weeks::load(tx, alice, next)?[1][0];
        assert_eq!(
            (
                &*meal.start_time,
                meal.items[0].pieces,
                meal.items[1].quantity
            ),
            ("13:00", false, 2.0)
        );
        Ok(())
    });
}

#[test]
fn rows_of_a_meal_change_and_move() {
    run(|tx, alice, bob| {
        let oats = food(tx, alice, "Oats", None)?;
        let egg = food(tx, alice, "Egg", Some(50.0))?;
        let soup = recipe(tx, alice, "Soup", false)?;
        let week = weeks::open(tx, alice, MONDAY)?.id;
        let meal = |day, name| weeks::add_meal(tx, alice, week, day, name, "", "");
        let (breakfast, lunch, snack) =
            (meal(0, "Breakfast")?, meal(0, "Lunch")?, meal(0, "Snack")?);
        let (tuesday, dinner) = (meal(1, "breakfast")?, meal(1, "Dinner")?);
        let a = weeks::add_item(tx, alice, breakfast, G(oats), 40.0, "g")?;
        let b = weeks::add_item(tx, alice, lunch, FoodId::Recipe(soup), 1.0, "")?;
        let e = weeks::add_item(tx, alice, lunch, G(egg), 2.0, "pz")?;
        let at = |item: i64| {
            let sql = "SELECT meal_id, sort_order FROM meal_items WHERE id = ?";
            tx.query_row(sql, [item], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .unwrap()
        };

        // Pieces need a weight; grams of a food in pieces are fine.
        let unit = |item| weeks::ingredient_row(tx, alice, item).unwrap().unit;
        let odd = weeks::add_item(tx, alice, snack, G(oats), 1.0, "pz");
        assert!(odd.is_ok_and(|item| unit(item) == "g"));
        let guest = household::add(tx, alice, "Guest", 1800.0)?;
        household::set_quantity(tx, alice, guest, e, 3.0)?;
        weeks::set_owner_skip(tx, alice, e, true)?;
        weeks::update_item(tx, alice, e, 3.0, "pz")?;
        assert_eq!(household::changes(tx, alice, week)?.quantities.len(), 1);
        weeks::update_item(tx, alice, e, 100.0, "g")?;
        assert_eq!(
            (
                unit(e),
                household::changes(tx, alice, week)?.quantities.len()
            ),
            ("g".into(), 0)
        );
        assert_eq!(number(tx, "SELECT sum(owner_skip) FROM meal_items"), 0);
        weeks::set_variations(tx, alice, b, &[(oats, 5.0)])?;
        assert!(matches!(
            weeks::update_item(tx, alice, b, 2.0, ""),
            Err(Error::Customized)
        ));
        weeks::set_variations(tx, alice, b, &[])?;
        weeks::update_item(tx, alice, b, 2.0, "")?;
        assert!(
            weeks::ingredient_row(tx, alice, b).is_err(),
            "a recipe is no ingredient"
        );
        weeks::replace_ingredient(tx, alice, e, oats, 10.0, "g")?;

        let place = weeks::place(tx, alice, a)?;
        let others: Vec<_> = place.others.iter().map(|o| o.0).collect();
        assert_eq!(
            (place.meal, place.day, others),
            (breakfast, 0, vec![lunch, snack])
        );
        weeks::move_item(tx, alice, a, lunch, Some(&[b, a, e]))?;
        assert_eq!((at(a), at(e)), ((lunch, 1), (lunch, 2)));
        weeks::move_item(tx, alice, a, snack, None)?;
        assert_eq!(at(a), (snack, 1));
        let next = weeks::open(tx, alice, date(2026, 12, 28))?.id;
        let elsewhere = weeks::add_meal(tx, alice, next, 0, "Breakfast", "", "")?;
        assert!(matches!(
            weeks::move_item(tx, alice, a, elsewhere, None),
            Err(Error::NotFound(What::Meal))
        ));

        // Another day: the meal of the same name, else the last, else a new one.
        let moved = weeks::move_item_to_day(tx, alice, a, 1)?;
        assert_eq!(
            (moved, at(a).0),
            (
                weeks::Moved {
                    from_day: 0,
                    to_day: 1
                },
                dinner
            )
        );
        weeks::move_item(tx, alice, a, breakfast, None)?;
        weeks::move_item_to_day(tx, alice, a, 1)?;
        assert_eq!(at(a).0, tuesday);
        weeks::move_item_to_day(tx, alice, a, 4)?;
        assert_eq!(
            weeks::meal(tx, alice, at(a).0)?,
            ("breakfast".into(), date(2026, 12, 25))
        );
        assert!(weeks::move_item_to_day(tx, alice, a, 7).is_err());
        let accent = meal(5, "\u{e8}spresso")?;
        meal(5, "Zzz")?;
        let capital = meal(2, "\u{c8}spresso")?;
        let row = weeks::add_item(tx, alice, capital, G(oats), 1.0, "g")?;
        weeks::move_item_to_day(tx, alice, row, 5)?;
        assert_eq!(at(row).0, accent);

        // A meal with cheats takes no rows.
        weeks::add_cheat(tx, alice, capital, G(oats), 1.0)?;
        assert!(weeks::move_item(tx, alice, a, capital, None).is_err());
        weeks::clear_cheats(tx, alice, capital)?;
        weeks::move_item(tx, alice, a, capital, None)?;
        assert!(matches!(
            weeks::reorder_meals(tx, alice, week, 0, &[lunch, lunch, snack]),
            Err(Error::ReorderMismatch)
        ));
        weeks::reorder_meals(tx, alice, week, 0, &[snack, lunch, breakfast])?;
        assert_eq!(weeks::load(tx, alice, week)?[0][0].id, snack);
        assert!(matches!(
            weeks::add_item(tx, bob, lunch, G(oats), 1.0, "g"),
            Err(Error::NotFound(What::Plan))
        ));
        Ok(())
    });
}

#[test]
fn nutrition_plans_and_coaches() {
    run(|tx, coach, client| {
        let own = nutrition_plans::active(tx, coach)?.id;
        assert_eq!(nutrition_plans::active(tx, coach)?.id, own);
        let library = nutrition_plans::create(tx, coach, "Library")?;
        nutrition_plans::set_active(tx, coach, library)?;
        assert_eq!(nutrition_plans::list(tx, coach)?[0].id, library);
        assert!(
            nutrition_plans::delete(tx, coach, library).is_err(),
            "the active one stays"
        );

        let fill = |u, plan, name: &str| {
            let meal = nutrition_plans::add_meal(tx, u, plan, "Breakfast")?;
            let main = nutrition_plans::add_variation(tx, u, plan, meal, None)?;
            let item = G(food(tx, u, name, Some(30.0))?);
            nutrition_plans::add_item(tx, u, plan, main, item, 2.0, "pz")?;
            Ok::<_, Error>(main)
        };
        let main = fill(coach, library, "Coach oats")?;
        // Also a letter that SQLite does not fold, which Go would add again (DV-220).
        nutrition_plans::add_meal(tx, coach, library, "Caffè")?;
        let names = ["BREAKFAST", "CAFFÈ", "Supper"].map(String::from);
        let meals = nutrition_plans::ensure_meals(tx, coach, library, &names)?;
        assert_eq!(meals.len(), 3);
        for name in ["caffè", "supper"] {
            nutrition_plans::delete_meal(tx, coach, library, meals[name])?;
        }
        nutrition_plans::duplicate_variation(tx, coach, library, main, Some("Sunday"))?;
        let [meal] = &nutrition_plans::load(tx, coach, library)?[..] else {
            panic!("not one meal");
        };
        let [first, copy] = &meal.variations[..] else {
            panic!("not two variations");
        };
        assert_eq!((&first.name, copy.name.as_deref()), (&None, Some("Sunday")));
        assert_eq!((copy.items[0].quantity, &*copy.items[0].unit), (2.0, "pz"));

        // The plan of the coach comes before the client's own.
        let suggested = |u| {
            let found = nutrition_plans::suggested(tx, u, "breakfast").unwrap();
            found.into_iter().map(|(i, _)| i.name).collect::<Vec<_>>()
        };
        assert!(!nutrition_plans::has_items(tx, client)?);
        coach::add_client(tx, coach, client)?;
        let other = users::create(tx, "other@x.example", "h", "Other")?;
        assert!(matches!(
            coach::add_client(tx, other, client),
            Err(Error::Taken(What::CoachClient))
        ));
        assert!(nutrition_plans::load(tx, client, library).is_err());
        coach::assign_plan(tx, coach, client, library)?;
        assert_eq!(nutrition_plans::load(tx, client, library)?.len(), 1);
        assert!(
            nutrition_plans::rename(tx, client, library, "Mine").is_err(),
            "it is only read"
        );
        // The plan of somebody else than the coach is not followed, nor read (DV-221).
        let give = "UPDATE coach_clients SET assigned_plan_id = ? WHERE client_id = ?";
        let others = nutrition_plans::active(tx, other)?.id;
        tx.execute(give, [others, client.get()])?;
        assert!(nutrition_plans::load(tx, client, others).is_err());
        assert_eq!(nutrition_plans::effective(tx, client)?, None);
        tx.execute(give, [library, client.get()])?;
        assert!(nutrition_plans::has_items(tx, client)?);
        let mine = nutrition_plans::active(tx, client)?.id;
        fill(client, mine, "Own muesli")?;
        assert_eq!(suggested(client), ["Coach oats"]);
        assert_eq!(
            coach::clients(tx, coach)?[0].plan,
            Some((library, "Library".into()))
        );
        coach::unassign_plan(tx, coach, client)?;
        assert_eq!(suggested(client), ["Own muesli"]);
        // Both of two meals whose names differ in a letter that SQLite does not fold; what they share is
        // there once (DV-220).
        let tea = G(food(tx, client, "Own tea", None)?);
        let milk = G(food(tx, client, "Own milk", None)?);
        for (name, foods) in [("TÈ", &[tea][..]), ("tè", &[tea, milk])] {
            let meal = nutrition_plans::add_meal(tx, client, mine, name)?;
            let main = nutrition_plans::add_variation(tx, client, mine, meal, None)?;
            for food in foods {
                nutrition_plans::add_item(tx, client, mine, main, *food, 1.0, "g")?;
            }
        }
        for name in ["TÈ", "tè", "Tè"] {
            let found = nutrition_plans::suggested(tx, client, name)?;
            let mut found: Vec<_> = found.into_iter().map(|(i, _)| i.name).collect();
            found.sort();
            assert_eq!(found, ["Own milk", "Own tea"], "{name}");
        }
        coach::remove_client(tx, coach, client)?;
        assert_eq!(coach::assignment(tx, client)?, None);
        Ok(())
    });
}

fn user_item<'a>(full: &'a shopping::ListFull, name: &str) -> &'a UserItem {
    full.user_items
        .iter()
        .find(|i| i.description == name)
        .unwrap()
}

#[test]
fn shopping_lists() {
    run(|tx, alice, bob| {
        let (list, resized) = shopping::open(tx, alice, MONDAY, None)?;
        assert_eq!((list.weeks, resized), (1, false));
        let of = |weeks| shopping::open(tx, alice, MONDAY, weeks).map(|(l, r)| (l.weeks, r));
        // DV-19: a number below one keeps the weeks; 4 is the most.
        assert_eq!(
            (of(Some(9))?, of(Some(0))?, of(Some(4))?),
            ((4, true), (4, false), (4, false))
        );
        let list = list.id;

        let yogurt = food(tx, alice, "Yogurt", Some(125.0))?;
        let pasta = food(tx, alice, "Pasta", None)?;
        let rice = food(tx, alice, "Rice", None)?;
        let new = |ingredient, quantity| NewItem {
            ingredient,
            quantity,
            by_hand: Default::default(),
            checked: false,
            ignored: false,
        };
        shopping::replace_items(
            tx,
            alice,
            list,
            &[new(yogurt, 500.0), new(pasta, 300.0), new(rice, 200.0)],
            &[],
        )?;
        let full = || shopping::load(tx, alice, list).unwrap();
        let row = |i: i64| {
            let full = full();
            let item = full.items.iter().find(|x| x.ingredient.id == i).unwrap();
            (item.quantity, item.checked, item.ignored)
        };

        // A name of the list and a unit that adds up: the row grows.
        assert!(shopping::add_item(tx, alice, list, " yogurt", 2.0, "pz")?);
        assert!(shopping::add_item(tx, alice, list, "Pasta", 50.0, "g")?);
        assert_eq!((row(yogurt).0, row(pasta).0), (750.0, 350.0));
        assert!(!shopping::add_item(tx, alice, list, "Pasta", 1.0, "pz")?);
        assert!(!shopping::add_item(tx, alice, list, "Candles", 4.0, "pz")?);
        assert!(!shopping::add_item(tx, alice, list, "Pepper", 0.5, "g")?);
        shopping::add_text_item(tx, alice, list, "Salt", "a bag")?;
        assert!(shopping::add_item(tx, alice, list, "X", 1.0, "kg").is_err());
        assert_eq!(user_item(&full(), "Pepper").quantity_text, "0.5 g");

        let id = |name| user_item(&full(), name).id;
        let (candles, pepper, salt) = (id("Candles"), id("Pepper"), id("Salt"));
        // Too much for a row: an item of its own.
        assert!(!shopping::add_item(
            tx, alice, list, "Rice", 999_900.0, "g"
        )?);
        assert_eq!(row(rice).0, 200.0);
        shopping::remove_item(tx, alice, id("Rice"))?;
        let grams = |q| Have::Some(q, "g".into());
        let pieces = |q| Have::Some(q, "pz".into());
        shopping::apply_at_home(
            tx,
            alice,
            list,
            &[
                (RowKey::Ingredient(pasta), Have::All),
                (RowKey::Ingredient(yogurt), pieces(2.0)),
                (RowKey::Ingredient(rice), grams(250.0)),
                (RowKey::UserItem(candles), pieces(1.0)),
                (RowKey::UserItem(pepper), Have::All),
                (RowKey::UserItem(salt), Have::Nothing),
                (RowKey::Ingredient(999), Have::All),
            ],
        )?;
        assert_eq!(
            (row(pasta), row(yogurt)),
            ((350.0, false, true), (500.0, false, false))
        );
        assert!(row(rice).2, "more than it needs");
        let now = full();
        assert_eq!(
            user_item(&now, "Candles").quantity,
            Some((3.0, "pz".into()))
        );
        assert_eq!(user_item(&now, "Candles").quantity_text, "3 pz");
        assert!(user_item(&now, "Pepper").ignored && !user_item(&now, "Salt").ignored);
        for (key, have) in [
            (RowKey::Ingredient(yogurt), grams(0.0)),
            (RowKey::Ingredient(yogurt), grams(f64::NAN)),
            (RowKey::Ingredient(pasta), pieces(1.0)),
            (RowKey::Ingredient(pasta), Have::Some(1.0, "ml".into())),
            (RowKey::UserItem(salt), grams(1.0)),
            (RowKey::UserItem(candles), grams(1.0)),
        ] {
            let got = shopping::apply_at_home(tx, alice, list, &[(key, have.clone())]);
            assert!(
                matches!(got, Err(Error::Invalid(_))),
                "{key} {have:?}: {got:?}"
            );
        }

        shopping::check(tx, alice, RowId::UserItem(salt), Flag::Toggle)?;
        shopping::check(tx, alice, RowId::UserItem(salt), Flag::Set(true))?;
        assert!(user_item(&full(), "Salt").checked);
        shopping::check(tx, alice, RowId::UserItem(salt), Flag::Toggle)?;
        assert!(!user_item(&full(), "Salt").checked);
        let item = full()
            .items
            .iter()
            .find(|i| i.ingredient.id == yogurt)
            .unwrap()
            .id;
        shopping::set_quantity(tx, alice, item, 3.0, "pz")?;
        assert_eq!(row(yogurt).0, 375.0);
        assert!(shopping::set_quantity(tx, alice, item, 1e7, "g").is_err());
        shopping::update_item(tx, alice, salt, "Sea salt", Quantity::Number(2.0, "pz"))?;
        assert_eq!(
            user_item(&full(), "Sea salt").quantity,
            Some((2.0, "pz".into()))
        );
        shopping::update_item(tx, alice, salt, "Salt", Quantity::Text(" a bag "))?;
        assert_eq!(user_item(&full(), "Salt").quantity, None);

        // The rows a page does not show keep their order after those it does.
        let (a, b, c) = (
            RowKey::Ingredient(yogurt),
            RowKey::UserItem(salt),
            RowKey::Ingredient(pasta),
        );
        shopping::save_order(tx, alice, list, &[c, b, a, RowKey::Ingredient(999), c])?;
        shopping::save_order(tx, alice, list, &[a])?;
        let order = full().order;
        assert_eq!((order.len(), order[&a], order[&c], order[&b]), (3, 0, 1, 2));
        // A pair is one, both ways; the order is of the text: "i10" comes before "i9".
        let (nine, ten) = (RowKey::Ingredient(9), RowKey::Ingredient(10));
        assert_eq!((nine.pair(ten), ten.pair(nine)), ((ten, nine), (ten, nine)));
        for (x, y) in [(a, b), (b, a)] {
            shopping::keep_apart(tx, alice, list, x, y)?;
        }
        let saved = "SELECT count(*) FROM shopping_similar_dismissed";
        assert_eq!(number(tx, saved), 1);
        assert!(full().kept_apart.contains(&b.pair(a)));
        for bad in [
            "",
            "i",
            "i0",
            "i-1",
            "i05",
            "i+5",
            "x1",
            "i1 ",
            "\u{e8}1",
            "i99999999999999999999",
        ] {
            assert_eq!(RowKey::parse(bad), None, "{bad}");
        }
        assert_eq!(RowKey::parse("u7"), Some(RowKey::UserItem(7)));

        assert_eq!(shopping::grouping(tx, alice)?, shopping::Grouping::None);
        shopping::set_grouping(tx, alice, shopping::Grouping::Custom)?;
        assert_eq!(shopping::grouping(tx, alice)?, shopping::Grouping::Custom);

        // The items of past lists.
        let next = shopping::open(tx, alice, date(2026, 12, 28), None)?.0.id;
        let past = shopping::past_lists(tx, alice, date(2026, 12, 28), 4)?;
        let ids: Vec<_> = past[0].1.iter().map(|i| i.id).collect();
        assert_eq!((past.len(), ids.len()), (1, 4));
        assert!(shopping::past_lists(tx, alice, MONDAY, 4)?.is_empty());
        shopping::add_text_item(tx, alice, next, "CANDLES", "")?;
        assert_eq!(shopping::copy_items(tx, alice, next, &ids)?, 3);
        assert_eq!(shopping::copy_items(tx, alice, next, &ids)?, 0);
        assert_eq!(shopping::copy_items(tx, alice, list, &ids)?, 0);
        assert_eq!(
            user_item(&shopping::load(tx, alice, next)?, "Salt").quantity_text,
            "a bag"
        );
        let _ = bob;
        Ok(())
    });
}

#[test]
fn shopping_suggestions() {
    run(|tx, alice, bob| {
        let first = shopping::open(tx, alice, MONDAY, None)?.0.id;
        let second = shopping::open(tx, alice, date(2026, 12, 28), None)?.0.id;
        let bobs = shopping::open(tx, bob, MONDAY, None)?.0.id;
        for (u, list, name, quantity) in [
            (alice, first, "Candles", 2.0),
            (alice, first, "Cane", 1.0),
            (alice, second, "candles", 4.0),
            (alice, second, "Candles scented", 1.0),
            (alice, second, "100% cotton", 0.0),
            (alice, second, "\u{c8}vian", 1.0),
            (bob, bobs, "Candy of Bob", 1.0),
        ] {
            shopping::add_item(tx, u, list, name, quantity, "pz")?;
        }
        let find = |q: &str, limit| shopping::suggestions(tx, alice, q, limit).unwrap();
        let got = find("can", 6);
        assert_eq!(got.len(), 3);
        // Used twice, with the quantity of the last time.
        let (last, quantity) = (&got[0].description, &got[0].quantity);
        assert_eq!(
            (&**last, quantity, got[0].uses),
            ("candles", &Some((4.0, "pz".into())), 2)
        );
        assert_eq!(find("scent", 6).len(), 1);
        assert_eq!(find("can", 1).len(), 1);
        assert_eq!(find("%", 6), []);
        assert_eq!(find("  ", 6), []);
        assert_eq!(find("100%", 6)[0].quantity, None);
        assert_eq!(find("\u{c8}v", 6).len(), 1);
        Ok(())
    });
}

#[test]
fn shops_and_their_order() {
    run(|tx, alice, _| {
        let keys = || {
            let sources = stores::sources(tx, alice).unwrap();
            let key = |s: &Source| match s {
                Source::OpenFoodFacts { .. } => SourceKey::OpenFoodFacts,
                Source::Plugin(p) => SourceKey::Plugin(p.id),
            };
            sources.iter().map(key).collect::<Vec<_>>()
        };
        const OFF: SourceKey = SourceKey::OpenFoodFacts;
        assert_eq!(keys(), [OFF]);
        let add = |name: &str| stores::add(tx, alice, name, "https://a.example", "sealed");
        let (a, b, c) = (add("  A  ")?, add("B")?, add("C")?);
        assert!(add("").is_err() && add(&"x".repeat(61)).is_err());
        let builtin = stores::add_builtin(tx, alice, "conad", "Conad")?;
        assert_eq!(stores::add_builtin(tx, alice, "conad", "Conad")?, builtin);
        assert!(stores::get(tx, alice, builtin)?.is_builtin());
        assert!(stores::update(tx, alice, builtin, "X", "https://x.example", None).is_err());
        add("E")?;
        assert!(add("F").is_err(), "five at most");
        assert_eq!((keys()[0], keys().len()), (OFF, 6));

        let p = SourceKey::Plugin;
        stores::reorder(tx, alice, &[p(b), OFF, p(a), p(999), p(b)])?;
        assert_eq!(keys()[..4], [p(b), OFF, p(a), p(c)]);
        stores::reorder(tx, alice, &[p(c)])?;
        assert_eq!((keys()[0], keys()[5]), (p(c), OFF));
        stores::delete(tx, alice, c)?;
        assert_eq!((keys()[0], keys()[4]), (p(b), OFF));

        stores::update(tx, alice, a, "A2", "https://a2.example", None)?;
        assert_eq!(stores::get(tx, alice, a)?.token_sealed, "sealed");
        stores::update(tx, alice, a, "A2", "https://a2.example", Some("new"))?;
        assert_eq!(stores::get(tx, alice, a)?.token_sealed, "new");

        let oats = food(tx, alice, "Oats", None)?;
        let mut product = Product {
            id: "p1".into(),
            name: "Oats".into(),
            size_quantity: 500.0,
            size_unit: "g".into(),
            price_cents: Some(189),
            currency: "EUR".into(),
            available: true,
        };
        stores::save_link(tx, alice, oats, a, &product)?;
        assert_eq!(stores::linked_ingredient(tx, alice, a, "p1")?, Some(oats));
        stores::set_price(tx, alice, a, "p1", None, false)?;
        let links = stores::links(tx, alice, &[oats, 12345])?;
        let link = &links[&oats];
        assert_eq!((links.len(), &*link.plugin_name), (1, "A2"));
        assert_eq!(
            (link.product.price_cents, link.product.available),
            (None, false)
        );
        product.id = "p2".into();
        stores::save_link(tx, alice, oats, a, &product)?;
        assert_eq!(stores::linked_ingredient(tx, alice, a, "p1")?, None);
        stores::delete(tx, alice, a)?;
        assert!(stores::links(tx, alice, &[oats])?.is_empty());
        Ok(())
    });
}

#[test]
fn reminders_and_devices() {
    run(|tx, alice, bob| {
        let first = notifications::reminders(tx, alice)?;
        assert_eq!(
            first.iter().map(|r| r.kind).collect::<Vec<_>>(),
            [Kind::Water, Kind::Gym, Kind::Meals]
        );
        assert!(first.iter().all(|r| !r.enabled));
        assert_eq!(notifications::reminders(tx, alice)?, first);

        let water = Reminder {
            enabled: true,
            start: "09:00".into(),
            end: "21:00".into(),
            every_min: 60,
            ..first[0].clone()
        };
        notifications::save(tx, alice, &water)?;
        assert_eq!(notifications::reminders(tx, alice)?[0], water);
        // Without an end it stops at 20:00.
        let open = Reminder {
            end: String::new(),
            ..water.clone()
        };
        notifications::save(tx, alice, &open)?;
        assert_eq!(notifications::reminders(tx, alice)?[0].end, "20:00");
        let gym = Reminder {
            start: "18:00".into(),
            ..first[1].clone()
        };
        let custom = Reminder {
            id: 0,
            kind: Kind::Custom,
            title: " Vitamin ".into(),
            enabled: true,
            ..gym.clone()
        };
        for bad in [
            Reminder {
                end: "08:00".into(),
                ..water.clone()
            },
            Reminder {
                every_min: 5,
                ..water.clone()
            },
            Reminder {
                days: 0,
                ..gym.clone()
            },
            Reminder {
                days: 128,
                ..gym.clone()
            },
            Reminder {
                lead_min: 999,
                ..gym.clone()
            },
            Reminder {
                title: " ".into(),
                ..custom.clone()
            },
            Reminder {
                start: "8am".into(),
                ..custom.clone()
            },
        ] {
            assert!(notifications::save(tx, alice, &bad).is_err(), "{bad:?}");
        }
        notifications::save(tx, alice, &custom)?;
        assert_eq!(notifications::reminders(tx, alice)?[3].title, "Vitamin");
        assert!(
            notifications::delete(tx, alice, water.id).is_err(),
            "a built-in one stays"
        );

        let add = |u, url: &str, key| {
            notifications::add_device(tx, u, url, key, "auth", &"\u{e8}".repeat(200))
        };
        assert_eq!(notifications::enabled(tx)?, []);
        add(alice, "https://push.example/1", "k")?;
        assert_eq!(notifications::enabled(tx)?.len(), 2);
        assert_eq!(
            number(tx, "SELECT length(user_agent) FROM push_subscriptions"),
            150
        );
        add(bob, "https://push.example/1", "k2")?;
        assert!(
            notifications::devices(tx, alice)?.is_empty(),
            "a device is of one user"
        );
        for i in 2..=notifications::MAX_DEVICES {
            add(bob, &format!("https://push.example/{i}"), "k")?;
        }
        assert!(add(bob, "https://push.example/more", "k").is_err());
        add(bob, "https://push.example/1", "k3")?;
        assert_eq!(notifications::devices(tx, bob)?[0].p256dh, "k3");

        notifications::set_time_zone(tx, alice, "Europe/Rome")?;
        assert!(notifications::set_time_zone(tx, alice, "Nowhere/Land").is_err());
        let s = notifications::settings(tx, alice)?;
        assert_eq!(
            (s.quiet_on, &*s.quiet_from, &*s.quiet_to),
            (true, "22:00", "07:00")
        );
        notifications::save_quiet(tx, alice, false, "23:00", "06:00")?;
        assert!(notifications::save_quiet(tx, alice, true, "25:00", "06:00").is_err());
        assert_eq!(notifications::settings(tx, alice)?.time_zone, "Europe/Rome");

        notifications::set_muted_meals(tx, alice, &["Dinner", " \u{c8}spresso ", ""])?;
        let muted = notifications::muted_meals(tx, alice)?;
        assert!(muted.len() == 2 && muted.contains("dinner") && muted.contains("\u{e8}spresso"));
        assert!(notifications::mark_sent(tx, alice, "k")?);
        assert!(!notifications::mark_sent(tx, alice, "k")?);
        assert!(notifications::mark_sent(tx, bob, "k")?);
        tx.execute(
            "UPDATE notification_log SET sent_at = datetime('now', '-3 days') WHERE user_id = ?",
            [bob.get()],
        )?;
        notifications::forget_old_sent(tx)?;
        assert_eq!(number(tx, "SELECT count(*) FROM notification_log"), 1);
        Ok(())
    });
}

#[test]
fn sign_in_secrets_are_used_once() {
    run(|tx, alice, bob| {
        let now: Timestamp = "2026-12-23T10:00:00Z".parse().unwrap();
        let after = |s| now + SignedDuration::from_secs(s);

        let token = api_tokens::create(tx, alice, "script", [7; 32])?;
        assert_eq!(api_tokens::authenticate(tx, &token)?, alice);
        assert!(api_tokens::authenticate(tx, "nutreek_x").is_err());
        assert!(api_tokens::list(tx, alice)?[0].last_used_at.is_none());
        api_tokens::touch(tx, &token)?;
        assert!(api_tokens::list(tx, alice)?[0].last_used_at.is_some());
        assert_eq!(
            number(
                tx,
                &format!("SELECT count(*) FROM api_tokens WHERE token_hash = '{token}'")
            ),
            0
        );
        api_tokens::revoke_all(tx, alice)?;
        assert!(api_tokens::authenticate(tx, &token).is_err());

        let (hour, gap) = (after(3600), SignedDuration::from_secs(60));
        password_resets::create(tx, alice, "one", now, hour, gap)?;
        let soon = password_resets::create(tx, alice, "two", after(59), after(3659), gap);
        assert!(matches!(soon, Err(Error::TooSoon)));
        password_resets::create(tx, alice, "two", after(60), after(3660), gap)?;
        assert!(!password_resets::is_valid(tx, "one", now)?);
        assert!(password_resets::is_valid(tx, "two", now)?);
        assert!(
            password_resets::consume(tx, "two", after(3660)).is_err(),
            "expired"
        );
        assert_eq!(password_resets::consume(tx, "two", now)?, alice);
        assert!(password_resets::consume(tx, "two", now).is_err());
        for user in [alice, bob] {
            let link = format!("of {}", user.get());
            password_resets::create(tx, user, &link, now, hour, gap)?;
        }
        users::set_password(tx, alice, "new")?;
        for (user, works) in [(alice, false), (bob, true)] {
            let link = format!("of {}", user.get());
            assert_eq!(password_resets::is_valid(tx, &link, now)?, works, "DV-83");
        }

        identities::link(tx, alice, "https://id.example", "s1")?;
        assert_eq!(identities::user(tx, "https://id.example", "s1")?, alice);
        assert!(identities::user(tx, "https://other.example", "s1").is_err());
        assert!(matches!(
            identities::link(tx, bob, "https://id.example", "s1"),
            Err(Error::Taken(_))
        ));

        assert!(!two_factor::get(tx, alice)?.is_on());
        two_factor::enable_totp(tx, alice, 5)?;
        assert!(!two_factor::get(tx, alice)?.totp_on, "there is no secret");
        two_factor::set_pending_totp(tx, alice, "sealed")?;
        two_factor::enable_totp(tx, alice, 5)?;
        let steps = [5, 6, 6, 4, 7].map(|s| two_factor::use_step(tx, alice, s).unwrap());
        assert_eq!(steps, [false, true, false, false, true]);
        // The fifth try locks, for five minutes; then the count starts again.
        for _ in 0..5 {
            assert!(two_factor::reserve(tx, alice, now)?);
        }
        assert!(!two_factor::reserve(tx, alice, after(299))?);
        assert!(two_factor::get(tx, alice)?.is_locked(after(299)));
        assert!(two_factor::reserve(tx, alice, after(300))?);
        assert_eq!(two_factor::get(tx, alice)?.failed, 1);

        two_factor::store_email_code(tx, alice, "salt", "123456", after(600), now)?;
        let sent = two_factor::get(tx, alice)?;
        assert!(sent.has_new_email_code(after(59)) && !sent.has_new_email_code(after(60)));
        two_factor::email_code_failed(tx, alice, "another")?;
        assert!(two_factor::get(tx, alice)?.has_new_email_code(now));
        two_factor::email_code_failed(tx, alice, "salt")?;
        assert!(!two_factor::get(tx, alice)?.has_new_email_code(now));
        assert!(!two_factor::use_email_code(
            tx,
            alice,
            "123456",
            after(600)
        )?);
        assert!(!two_factor::use_email_code(tx, alice, "123457", now)?);
        assert!(two_factor::use_email_code(tx, alice, "123456", now)?);
        assert!(!two_factor::use_email_code(tx, alice, "123456", now)?);
        let codes = ["a", "b"].map(|c| (format!("salt {c}"), c.to_owned()));
        two_factor::replace_recovery_codes(tx, alice, &codes)?;
        assert!(two_factor::use_recovery_code(tx, alice, "b", now)?);
        assert!(!two_factor::use_recovery_code(tx, alice, "b", now)?);
        assert!(!two_factor::use_recovery_code(tx, bob, "a", now)?);
        assert_eq!(two_factor::recovery_codes_left(tx, alice)?, 1);

        fn key<'a>(handle: &'a [u8], id: &'a [u8]) -> passkeys::New<'a> {
            passkeys::New {
                user_handle: handle,
                credential_id: id,
                name: "k",
                credential: "{}",
                sign_count: 3,
            }
        }
        passkeys::add(tx, alice, &key(b"h", b"1"), now)?;
        assert!(passkeys::add(tx, alice, &key(b"other", b"2"), now).is_err());
        assert!(matches!(
            passkeys::add(tx, bob, &key(b"b", b"1"), now),
            Err(Error::Taken(What::Passkey))
        ));
        let id = passkeys::list(tx, alice)?[0].id;
        // A count that does not go forward is of a copy.
        let touched = [3, 4, 4].map(|n| passkeys::touch(tx, alice, id, "{}", n, now).unwrap());
        assert_eq!(touched, [false, true, false]);
        for i in 2..=passkeys::MAX_PASSKEYS as u8 {
            passkeys::add(tx, alice, &key(b"h", &[i]), now)?;
        }
        assert!(passkeys::add(tx, alice, &key(b"h", b"more"), now).is_err());
        Ok(())
    });
}

#[test]
fn logs_of_each_day() {
    run(|tx, alice, bob| {
        let (day, next) = (MONDAY, date(2026, 12, 22));
        for ml in [250, 500] {
            water::log(tx, alice, day, ml)?;
        }
        water::log(tx, bob, day, 9)?;
        assert_eq!(
            (
                water::total(tx, alice, day)?,
                water::total(tx, alice, next)?
            ),
            (750, 0)
        );
        water::delete_last(tx, alice, day)?;
        assert_eq!(
            water::totals(tx, alice, day, next)?
                .into_iter()
                .collect::<Vec<_>>(),
            [(day, 250)]
        );

        let run_id = workout::activities(tx, alice)?[0].id;
        let climb = workout::create_activity(tx, alice, "Climbing", 500.0)?;
        assert!(workout::activities(tx, bob)?.iter().all(|a| a.id != climb));
        workout::log(tx, alice, run_id, day, 30, "18:00", Some("rain"))?;
        let log = workout::log(tx, alice, climb, day, 60, "", None)?;
        // For 70 kg, or without a weight: as written.
        assert_eq!(workout::get(tx, alice, log)?.kcal, 500.0);
        workout::update(tx, alice, log, climb, 30, "07:00")?;
        assert_eq!(workout::copy_day(tx, alice, day, next)?, 2);
        let logs = workout::range(tx, alice, day, next)?;
        assert_eq!(logs.len(), 4);
        assert_eq!((logs[0].date, &*logs[0].at_time), (next, "18:00"));
        assert_eq!(workout::recent(tx, alice, 5)?.len(), 2);
        // DV-15: a stored number that is none names its row.
        tx.execute(
            "UPDATE workout_logs SET kcal_burned = 9e999 WHERE id = ?",
            [log],
        )?;
        let bad = why(workout::get(tx, alice, log));
        assert!(
            bad.contains(&format!("kcal_burned of the row that starts with {log}")),
            "{bad}"
        );

        weight::log(tx, alice, next, 70.5, Some("note"))?;
        weight::log(tx, alice, day, 71.0, None)?;
        let kg: Vec<_> = weight::last(tx, alice, 5)?
            .iter()
            .map(|w| w.weight_kg)
            .collect();
        assert_eq!(kg, [70.5, 71.0]);
        Ok(())
    });
}

#[test]
fn ingredients_are_found_by_their_words() {
    run(|tx, alice, bob| {
        let named = |name: &str| food(tx, alice, name, None);
        let (whole, plain) = (named("Pane integrale")?, named("Pane")?);
        named("Integratore")?;
        named("100% cotton_wool")?;
        let find = |q: &str| {
            let found = ingredients::search(tx, bob, q, 10).unwrap();
            found.into_iter().map(|i| i.food.name).collect::<Vec<_>>()
        };
        assert_eq!(find("INTEG pan"), ["Pane integrale"]);
        assert_eq!(find("pane").len(), 2);
        assert_eq!(find("%"), ["100% cotton_wool"], "no wildcard");
        // What the user plans comes first.
        let week = weeks::open(tx, bob, MONDAY)?.id;
        let meal = weeks::add_meal(tx, bob, week, 0, "Lunch", "", "")?;
        weeks::add_item(tx, bob, meal, G(whole), 1.0, "g")?;
        assert_eq!(find("pan"), ["Pane integrale", "Pane"]);
        assert_eq!(find("pane")[0], "Pane", "the very name comes before it");

        // An imported product takes the place of one made by hand.
        let values = ingredients::Values {
            name: "PANE  BIANCO",
            brand: Some("Mulino"),
            unit: nutrition::Unit::Gram,
            per_100: Default::default(),
            unit_weight_g: None,
            default_quantity: None,
            micros: Default::default(),
        };
        let off = ingredients::create_off(tx, None, "2000000000008", &values)?;
        let twice = ingredients::create_off(tx, None, "2000000000008", &values);
        assert!(matches!(twice, Err(Error::Taken(What::Barcode))));
        ingredients::supersede(tx, plain, off)?;
        assert_eq!(ingredients::get(tx, plain)?.superseded_by, Some(off));
        assert!(!find("pane").contains(&"Pane".into()));
        let codes = ["2000000000008".to_owned(), "2".to_owned()];
        assert_eq!(ingredients::known_barcodes(tx, &codes)?.len(), 1);
        Ok(())
    });
}

#[test]
fn the_catalog_is_searched_by_prefix_without_accents() {
    run(|tx, _, _| {
        for (code, name, brand, kcal, complete) in [
            ("1", "Cr\u{e8}me fra\u{ee}che", "Latteria", 300, true),
            ("2", "Creme caramel", "Latteria", 150, true),
            ("3", "CREME CARAMEL", "Latteria", 150, true),
            ("4", "Creme caramel", "Latteria", 150, false),
            ("5", "Olio d'oliva", "Frantoio", 822, true),
        ] {
            tx.execute(
                "INSERT INTO off_products (barcode, product_name, brands, quantity, kcal_per_100, protein_per_100,
                     carbs_per_100, fat_per_100, has_full_nutrients, updated_at) VALUES (?, ?, ?, '1 l', ?, 1, 1, 1, ?, 0)",
                (code, name, brand, kcal, complete),
            )?;
        }
        let find = |q: &str| {
            let found = off::search(tx, q, 10).unwrap();
            found.into_iter().map(|p| p.barcode).collect::<Vec<_>>()
        };
        assert_eq!(find("CREME fra"), ["1"]);
        assert_eq!(
            find("creme").len(),
            2,
            "one of the two that differ in the barcode"
        );
        assert_eq!(find("frantoio oliva 1"), ["5"]);
        for none in ["", "\" * :", "caramel fraiche"] {
            assert_eq!(find(none), Vec::<String>::new(), "{none}");
        }
        for odd in [
            "OR",
            "oliva AND",
            "oliva\"",
            "NEAR(oliva)",
            "-oliva",
            "brands:oliva",
        ] {
            off::search(tx, odd, 10)?;
        }
        assert!(!off::by_barcode(tx, "4")?.unwrap().is_complete);
        // DV-67: a number below 0, stored as complete by Go.
        tx.execute(
            "INSERT INTO off_products (barcode, product_name, brands, quantity, kcal_per_100, protein_per_100,
                 carbs_per_100, fat_per_100, has_full_nutrients, updated_at) VALUES ('6', 'Aceto', '', '1 l', 20, 1, -1, 1, 1, 0)",
            [],
        )?;
        assert_eq!(find("aceto"), Vec::<String>::new());
        assert!(!off::by_barcode(tx, "6")?.unwrap().is_complete);
        assert_eq!(off::by_barcode(tx, "9")?, None);
        Ok(())
    });
}

thread_local!(static STATEMENTS: Cell<usize> = const { Cell::new(0) });

/// 06, OC-01, OC-02 and OC-04: the pages that show many rows run the same statements for one row and
/// for many.
#[test]
fn reads_run_a_fixed_number_of_statements() {
    let (dir, db) = fresh();
    let (alice, _) = accounts(&db);
    let grow = |n: i64| {
        db.write_blocking(|tx| {
            let week = weeks::open(tx, alice, MONDAY)?.id;
            let plan = nutrition_plans::active(tx, alice)?.id;
            let list = shopping::open(tx, alice, MONDAY, None)?.0.id;
            let mut items = Vec::new();
            for i in 0..n {
                let tag = format!("{n}-{i}");
                let ingredient = food(tx, alice, &tag, None)?;
                items.push(NewItem {
                    ingredient,
                    quantity: 1.0,
                    by_hand: Default::default(),
                    checked: false,
                    ignored: false,
                });
                let r = recipe(tx, alice, &tag, false)?;
                recipes::add_item(tx, alice, r, ingredient, 1.0, "g")?;
                let meal = weeks::add_meal(tx, alice, week, i % 7, "Lunch", "", "")?;
                let row = weeks::add_item(tx, alice, meal, FoodId::Recipe(r), 1.0, "")?;
                weeks::set_variations(tx, alice, row, &[(ingredient, 1.0)])?;
                weeks::add_item(tx, alice, meal, G(ingredient), 1.0, "g")?;
                weeks::add_cheat(tx, alice, meal, FoodId::Recipe(r), 1.0)?;
                // More than the user may add (DV-223).
                let sql = "INSERT INTO nutritionist_meal_types (plan_id, name) VALUES (?, ?)";
                tx.execute(sql, (plan, &tag))?;
                let sql = "INSERT INTO nutritionist_meal_variations (meal_type_id) VALUES (?)";
                tx.execute(sql, [tx.last_insert_rowid()])?;
                let variation = tx.last_insert_rowid();
                nutrition_plans::add_item(tx, alice, plan, variation, G(ingredient), 1.0, "g")?;
                shopping::add_text_item(tx, alice, list, &tag, "")?;
            }
            shopping::replace_items(tx, alice, list, &items, &[])?;
            Ok((
                week,
                plan,
                list,
                items.iter().map(|i| i.ingredient).collect::<Vec<_>>(),
            ))
        })
        .unwrap()
    };
    // The connections of the store are not for hooks.
    let mut c = Connection::open(dir.path().join("nutreek.db")).unwrap();
    let count = |_: TraceEvent<'_>| STATEMENTS.set(STATEMENTS.get() + 1);
    c.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(count))
        .unwrap();
    let measure = |(week, plan, list, ids): &(i64, i64, i64, Vec<i64>)| {
        let reads: [&dyn Fn() -> usize; 7] = [
            &|| {
                weeks::load(&c, alice, *week)
                    .unwrap()
                    .iter()
                    .map(Vec::len)
                    .sum()
            },
            &|| recipes::list(&c, alice).unwrap().len(),
            &|| recipes::per_serving(&c, alice).unwrap().len(),
            &|| nutrition_plans::load(&c, alice, *plan).unwrap().len(),
            &|| shopping::load(&c, alice, *list).unwrap().user_items.len(),
            &|| categories::of_ingredients(&c, alice, ids).unwrap().len(),
            &|| categories::allergens_of(&c, ids).unwrap().len(),
        ];
        reads.map(|read| {
            STATEMENTS.set(0);
            (read(), STATEMENTS.get())
        })
    };
    let one = measure(&grow(1));
    assert_eq!(
        one,
        [(1, 6), (1, 1), (1, 1), (1, 4), (1, 5), (0, 1), (0, 1)]
    );
    let many = measure(&grow(1500));
    assert_eq!(many.map(|m| m.1), one.map(|m| m.1));
    assert_eq!(many.map(|m| m.0), [1501, 1501, 1501, 1501, 1501, 0, 0]);
}

/// 06, OC-03: the indexes the new app adds are used.
#[test]
fn the_new_indexes_are_used() {
    run(|tx, _, _| {
        for (sql, index) in [
            (
                "SELECT * FROM shopping_user_items WHERE shopping_list_id = 1",
                "idx_shopping_user_items_list",
            ),
            (
                "UPDATE ingredients SET created_by = NULL WHERE created_by = 1",
                "idx_ingredients_created_by",
            ),
            (
                "SELECT * FROM meal_template_slots WHERE template_id = 1",
                "idx_meal_template_slots_template",
            ),
        ] {
            let plan: String =
                tx.query_row(&format!("EXPLAIN QUERY PLAN {sql}"), [], |r| r.get(3))?;
            assert!(plan.contains(index), "{sql}: {plan}");
        }
        Ok(())
    });
}
