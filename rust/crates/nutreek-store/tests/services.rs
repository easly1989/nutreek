//! What the services promise beside what go_states.rs compares with Go: one that refuses writes
//! nothing, one that reads makes no row (DV-09), two at once do not both pass a check (DV-30), and
//! what the new app does its own way.

mod common;

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use common::{dump, food, fresh, user};
use jiff::civil::{Date, date};
use jiff::{SignedDuration, Timestamp};
use nutreek_domain::nutrition::{Macros, Unit};
use nutreek_domain::profile::Form;
use nutreek_store::features::Gate;
use nutreek_store::ingredients::{Owner, Values};
use nutreek_store::recipes::Edit;
use nutreek_store::shopping::{Have, Quantity, RowKey};
use nutreek_store::shopping_plan::{MergeUndo, Merged, PlanRow};
use nutreek_store::*;
use tempfile::TempDir;

const MONDAY: Date = date(2026, 12, 21);
/// A week of Alice with no meals, and one she never opened.
const FREE: Date = date(2026, 12, 28);
const NEVER: Date = date(2027, 2, 1);

/// The accounts of states/seed.sql: 1 is Alice, 2 is Bob.
fn seeded() -> (TempDir, Db) {
    let (dir, db) = fresh();
    db.write_blocking(|tx| Ok(tx.execute_batch(include_str!("states/seed.sql"))?))
        .unwrap();
    (dir, db)
}

fn state(db: &Db) -> String {
    db.read_blocking(|c| Ok(dump(c))).unwrap()
}

/// Runs a service that must refuse; the database stays as it is.
fn refused<T: std::fmt::Debug>(db: &Db, service: impl FnOnce(&Write<'_>) -> Result<T>) -> Error {
    let before = state(db);
    let error = db.write_blocking(service).expect_err("it is not refused");
    assert!(before == state(db), "{error:?}, and it writes");
    error
}

fn count(db: &Db, sql: &str) -> i64 {
    db.read_blocking(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}

#[test]
fn a_week_that_cannot_be_filled_stays_as_it_is() {
    let (_dir, db) = seeded();
    let (alice, bob) = (user(1), user(2));
    for date in [MONDAY, date(2026, 12, 27)] {
        let full = refused(&db, |tx| planning::generate(tx, alice, date));
        assert!(matches!(full, Error::NotEmpty), "{full:?}");
    }
    // Bob has no target. The week he never opened is not made.
    let no_target = refused(&db, |tx| planning::generate(tx, bob, FREE));
    assert!(matches!(no_target, Error::NoTarget), "{no_target:?}");
    let empty = refused(&db, |tx| planning::copy_previous(tx, alice, NEVER));
    assert!(matches!(empty, Error::Empty), "{empty:?}");
    let foreign = refused(&db, |tx| planning::apply_template(tx, alice, NEVER, 2));
    let hidden = matches!(foreign, Error::Forbidden(_) | Error::NotFound(_));
    assert!(hidden, "{foreign:?}");

    db.write_blocking(|tx| {
        for item in 1..=7 {
            nutrition_plans::delete_item(tx, alice, 1, item)?;
        }
        Ok(())
    })
    .unwrap();
    let nothing = refused(&db, |tx| planning::generate(tx, alice, NEVER));
    assert!(matches!(nothing, Error::NothingToPick), "{nothing:?}");

    let before = state(&db);
    db.write_blocking(|tx| planning::reset(tx, alice, NEVER))
        .unwrap();
    assert!(before == state(&db), "a week was made to empty it");
}

/// The message of a refusal is saved in the same transaction, which then goes through: nothing may be
/// written before the checks.
#[test]
fn a_refusal_that_is_kept_leaves_no_week() {
    let (_dir, db) = seeded();
    let (alice, bob) = (user(1), user(2));
    let weeks = "SELECT count(*) FROM weekly_plans";
    let had = count(&db, weeks);
    db.write_blocking(|tx| {
        assert!(planning::copy_previous(tx, alice, NEVER).is_err());
        assert!(planning::apply_template(tx, alice, NEVER, 2).is_err());
        assert!(planning::generate(tx, bob, FREE).is_err());
        Ok(())
    })
    .unwrap();
    assert_eq!(count(&db, weeks), had);

    // The week before is there, without meals, then with a reminder alone; and a template without meals.
    let next = date(2027, 1, 4);
    let template = db
        .write_blocking(|tx| templates::create(tx, alice, "Empty"))
        .unwrap();
    for reminder in [false, true] {
        if reminder {
            db.write_blocking(|tx| weeks::add_reminder(tx, alice, 3, 0, "Pill", "", "08:00", ""))
                .unwrap();
        }
        let empty = refused(&db, |tx| planning::copy_previous(tx, alice, next));
        assert!(matches!(empty, Error::Empty), "{empty:?}");
        db.write_blocking(|tx| {
            assert!(planning::copy_previous(tx, alice, next).is_err());
            Ok(())
        })
        .unwrap();
        assert_eq!(count(&db, weeks), had);
    }
    // A week with a reminder alone is filled, and stays the same one.
    db.write_blocking(|tx| planning::apply_template(tx, alice, FREE, template))
        .unwrap();
    assert_eq!(count(&db, weeks), had);
}

/// DV-30: of two at once one passes, and the other sees what it did.
#[test]
fn checks_hold_with_two_at_once() {
    let (_dir, db) = seeded();
    let alice = user(1);
    let both = |service: fn(&Write<'_>) -> Result<()>| {
        let won = thread::scope(|s| {
            let runs = [(), ()].map(|()| s.spawn(|| db.write_blocking(service).is_ok()));
            runs.map(|run| run.join().unwrap())
        });
        assert_eq!(won.iter().filter(|w| **w).count(), 1);
    };
    both(|tx| planning::generate(tx, user(1), FREE).map(drop));
    let meals = "SELECT count(*) FROM meals WHERE weekly_plan_id = 3";
    assert_eq!(count(&db, meals), 21);

    let people = "SELECT count(*) FROM household_people WHERE user_id = 1";
    while count(&db, people) < 5 {
        db.write_blocking(|tx| household::add(tx, alice, "One more", 1800.0))
            .unwrap();
    }
    both(|tx| household::add(tx, user(1), "The last", 1800.0).map(drop));
    assert_eq!(count(&db, people), 6);
}

/// Nothing is left of a person who is removed, nor of those of an account that is deleted: the next
/// person can get the id. The shares have no foreign key for them.
#[test]
fn a_person_leaves_nothing() {
    let (_dir, db) = seeded();
    let alice = user(1);
    let tables = [
        "household_item_quantities",
        "household_meal_skips",
        "shopping_list_shares",
    ];
    let left = |who: &str| {
        let rows = |t| format!("SELECT count(*) FROM {t} WHERE person_id {who}");
        tables.map(|t| count(&db, &rows(t)))
    };
    let work_out = |tx: &Write<'_>| {
        let list = shopping_plan::show(tx, alice, MONDAY, None)?.list.id;
        shopping_plan::generate(tx, alice, list)
    };
    db.write_blocking(work_out).unwrap();
    for person in [1, 2] {
        let one = format!("= {person}");
        let [by_hand, _, shares] = left(&one);
        assert!(by_hand > 0 && shares > 0, "{person}");
        db.write_blocking(|tx| household::delete(tx, alice, person))
            .unwrap();
        assert_eq!(left(&one), [0; 3]);
    }
    db.write_blocking(|tx| {
        let sara = household::add(tx, alice, "Sara", 1800.0)?;
        household::set_quantity(tx, alice, sara, 10, 45.0)?;
        household::set_skip(tx, alice, sara, 15, true)?;
        work_out(tx)
    })
    .unwrap();
    let had = left("> 0");
    assert!(had.iter().all(|n| *n > 0), "{had:?}");
    db.write_blocking(|tx| users::delete(tx, alice)).unwrap();
    assert_eq!(left(">= 0"), [0; 3]);
}

/// The connections that read cannot write: what runs on one makes no row (OQ-30, DV-09).
#[test]
fn reading_makes_no_row() {
    let (_dir, db) = seeded();
    let (alice, bob) = (user(1), user(2));
    let before = state(&db);
    db.read_blocking(|c| {
        let stats = report::stats(c, bob, NEVER)?;
        assert_eq!((stats.weeks.len(), stats.tdee.estimated), (12, 0.0));
        let header = export::week_csv(c, alice, NEVER)?;
        assert_eq!(header.lines().count(), 1);
        export::user_json(c, bob, "2026-12-24T10:00:00Z".parse().unwrap())?;
        nutrition_plans::effective(c, bob)?;
        household::item(c, alice, MONDAY, 10)?;
        Ok(())
    })
    .unwrap();
    assert!(before == state(&db));

    // A new account has no plan, and looking for it makes none.
    db.write_blocking(|tx| {
        let new = users::create(tx, "new@x.example", "h", "New")?;
        assert_eq!(nutrition_plans::effective(tx, new)?, None);
        Ok(())
    })
    .unwrap();

    // The list has its rows; the weeks it covers are not made for it.
    let weeks = "SELECT count(*) FROM weekly_plans";
    let had = count(&db, weeks);
    let list = db.write_blocking(|tx| shopping_plan::show(tx, alice, NEVER, Some(4)));
    assert!(list.unwrap().items.is_empty());
    assert_eq!(count(&db, weeks), had);
}

#[test]
fn a_shown_list_is_worked_out_only_when_it_has_to() {
    let (_dir, db) = seeded();
    db.write_blocking(|tx| {
        let oats = |weeks| {
            let list = shopping_plan::show(tx, user(1), MONDAY, weeks).unwrap();
            let oats = list.items.iter().find(|i| i.ingredient.id == 1);
            oats.unwrap().quantity
        };
        // As the seed has it, although the meals need more.
        assert_eq!((oats(None), oats(Some(1))), (100.0, 100.0));
        assert_eq!(oats(Some(2)), 252.5);
        Ok(())
    })
    .unwrap();
}

/// What is kept between two requests names rows: only the user's own change.
#[test]
fn an_undo_reaches_only_the_rows_of_the_user() {
    let (_dir, db) = seeded();
    let undo = |list, item| MergeUndo {
        list,
        merged: Merged::Plan {
            from: 6,
            to: 5,
            before: None,
            retargeted: vec![],
            rows: vec![PlanRow {
                id: item,
                quantity: 999.0,
                unit: "g".into(),
                merged_unit: "g".into(),
                factor: 1.0,
            }],
            by_hand: Default::default(),
            to_by_hand: Default::default(),
        },
    };
    refused(&db, |tx| {
        shopping_plan::undo_merge(tx, user(1), 2, &undo(2, 20))
    });
    refused(&db, |tx| {
        shopping_plan::undo_merge(tx, user(1), 1, &undo(2, 20))
    });
    // Row 20 is of Bob; row 10 does not hold ingredient 5 any more.
    for item in [20, 10] {
        db.write_blocking(|tx| {
            tx.execute_batch("INSERT INTO shopping_list_merges VALUES (1, 6, 5)")?;
            shopping_plan::undo_merge(tx, user(1), 1, &undo(1, item))
        })
        .unwrap();
    }
    let changed = "SELECT count(*) FROM meal_items WHERE quantity = 999";
    assert_eq!(count(&db, changed), 0);
    let missing = refused(&db, |tx| {
        let (keep, drop) = (RowKey::Ingredient(1), RowKey::Ingredient(7));
        shopping_plan::merge(tx, user(1), 1, keep, drop)
    });
    assert!(matches!(missing, Error::Invalid("merge")), "{missing:?}");
}

/// DV-48: the client cannot open a private recipe of the coach, and the plan counts it.
#[test]
fn the_private_recipes_of_a_coach_count() {
    let (_dir, db) = seeded();
    let (alice, bob) = (user(1), user(2));
    db.write_blocking(|tx| {
        coach::add_client(tx, bob, alice)?;
        coach::assign_plan(tx, bob, alice, 2)?;
        // 1855 kcal of the 2000 of Alice; the other choice of the plan has about 400.
        let variation = nutrition_plans::add_variation(tx, bob, 2, 4, None)?;
        nutrition_plans::add_item(tx, bob, 2, variation, FoodId::Recipe(4), 70.0, "g")?;
        planning::generate(tx, alice, FREE)
    })
    .unwrap();
    let days = "SELECT count(*) FROM meal_items i JOIN meals m ON m.id = i.meal_id
                WHERE m.weekly_plan_id = 3 AND i.recipe_id = 4";
    assert_eq!(count(&db, days), 7);
}

/// DV-48: and a recipe of the client that the coach cannot see any more counts too.
#[test]
fn the_private_recipes_of_the_client_count() {
    let (_dir, db) = seeded();
    let (alice, bob) = (user(1), user(2));
    let soup = db
        .write_blocking(|tx| {
            coach::add_client(tx, bob, alice)?;
            coach::assign_plan(tx, bob, alice, 2)?;
            let sql = "INSERT INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100,
                           carbs_per_100, fat_per_100) VALUES (900, 'local', 'Plain', 'g', 100, 0, 0, 0)";
            tx.execute(sql, [])?;
            let mut values = recipes::Values {
                name: "Soup",
                description: None,
                servings: 1,
                is_public: true,
            };
            let soup = recipes::create(tx, alice, &values)?;
            recipes::add_item(tx, alice, soup, 900, 1900.0, "g")?;
            // 1900 kcal of the 2000 of Alice; the other choice of the plan has about 400.
            let variation = nutrition_plans::add_variation(tx, bob, 2, 4, None)?;
            nutrition_plans::add_item(tx, bob, 2, variation, FoodId::Recipe(soup), 1.0, "g")?;
            values.is_public = false;
            recipes::update(tx, alice, soup, &values)?;
            planning::generate(tx, alice, FREE)?;
            Ok(soup)
        })
        .unwrap();
    let days = format!(
        "SELECT count(*) FROM meal_items i JOIN meals m ON m.id = i.meal_id
         WHERE m.weekly_plan_id = 3 AND i.recipe_id = {soup}"
    );
    assert_eq!(count(&db, &days), 7);
}

/// What person `person` eats of a row of the week, when it was set by hand.
fn eats(tx: &Write<'_>, person: i64, item: i64) -> Option<f64> {
    let changes = household::changes(tx, user(1), 2).unwrap();
    changes.quantities.get(&person)?.get(&item).copied()
}

/// DV-49: when a row changes unit, what each person eats of it stays the same amount.
#[test]
fn the_quantities_of_people_follow_the_unit() {
    let (_dir, db) = seeded();
    let alice = user(1);
    let [egg, big, rice] = [2, 4, 5].map(RowKey::Ingredient);
    db.write_blocking(|tx| {
        // Two eggs, one for the Kid, are 100 g and 50 g of rice. After it the Guest gets 25 g.
        let undo = shopping_plan::merge(tx, alice, 1, rice, egg)?;
        assert_eq!(eats(tx, 2, 14), Some(50.0));
        household::set_quantity(tx, alice, 1, 14, 25.0)?;
        shopping_plan::undo_merge(tx, alice, 1, &undo)?;
        assert_eq!((eats(tx, 1, 14), eats(tx, 2, 14)), (Some(0.5), Some(1.0)));

        // A piece that weighs something else.
        household::set_quantity(tx, alice, 1, 17, 5.0)?;
        let undo = shopping_plan::merge(tx, alice, 1, egg, big)?;
        assert_eq!(eats(tx, 1, 17), Some(6.0));
        shopping_plan::undo_merge(tx, alice, 1, &undo)?;
        assert_eq!(eats(tx, 1, 17), Some(5.0));

        // Set in grams after the merge: there are no pieces to go back to.
        let undo = shopping_plan::merge(tx, alice, 1, egg, big)?;
        weeks::update_item(tx, alice, 17, 150.0, "g")?;
        household::set_quantity(tx, alice, 1, 17, 90.0)?;
        shopping_plan::undo_merge(tx, alice, 1, &undo)?;
        assert_eq!(eats(tx, 1, 17), None);

        // The ingredient loses the weight of a piece.
        let mut no_piece = Values {
            name: "Egg",
            brand: None,
            unit: Unit::Gram,
            per_100: Macros::default(),
            unit_weight_g: Some(55.0),
            default_quantity: None,
            micros: Default::default(),
        };
        ingredients::update(tx, 2, &no_piece)?;
        assert_eq!(eats(tx, 2, 14), Some(1.0));
        no_piece.unit_weight_g = None;
        ingredients::update(tx, 2, &no_piece)?;
        assert_eq!(eats(tx, 2, 14), Some(55.0));
        Ok(())
    })
    .unwrap();
}

/// The row of an ingredient in list 1: its quantity, and whether it is set aside.
fn row(tx: &Write<'_>, ingredient: i64) -> Option<(f64, bool)> {
    let list = shopping::load(tx, user(1), 1).unwrap();
    let row = list.items.iter().find(|i| i.ingredient.id == ingredient)?;
    // Without the noise of the sums.
    Some(((row.quantity * 1e6).round() / 1e6, row.ignored))
}

fn change(tx: &Write<'_>, ingredient: i64, quantity: f64) -> Result<()> {
    let list = shopping::load(tx, user(1), 1)?;
    let row = list.items.iter().find(|i| i.ingredient.id == ingredient);
    shopping::set_quantity(tx, user(1), row.unwrap().id, quantity, "g")
}

/// DV-50: an undo takes off what the merge added, and leaves what was changed after it.
#[test]
fn undoing_a_merge_keeps_the_later_changes() {
    let (_dir, db) = seeded();
    let alice = user(1);
    let candles = |tx: &Write<'_>| {
        let list = shopping::load(tx, alice, 1).unwrap();
        let of = |name| list.user_items.iter().find(|i| i.description == name);
        let text = |i: &shopping::UserItem| i.quantity_text.clone();
        (of("Candles").map(text), of("candles").map(text))
    };
    let (undo, items) = db
        .write_blocking(|tx| {
            let (rice, typed) = (RowKey::Ingredient(5), RowKey::UserItem(3));
            let undo = shopping_plan::merge(tx, alice, 1, rice, typed)?;
            change(tx, 5, 260.0)?;
            shopping_plan::undo_merge(tx, alice, 1, &undo)?;
            assert_eq!(row(tx, 5), Some((210.0, false)));

            let (kept, other) = (RowKey::UserItem(1), RowKey::UserItem(2));
            let items = shopping_plan::merge(tx, alice, 1, kept, other)?;
            Ok((undo, items))
        })
        .unwrap();
    // Less than what was merged, or another unit: nothing to take it off.
    for (quantity, unit) in [(2.0, "pz"), (300.0, "g")] {
        db.write_blocking(|tx| {
            shopping::update_item(tx, alice, 1, "Candles", Quantity::Number(quantity, unit))
        })
        .unwrap();
        refused(&db, |tx| shopping_plan::undo_merge(tx, alice, 1, &items));
    }
    db.write_blocking(|tx| {
        shopping::update_item(tx, alice, 1, "Candles", Quantity::Number(10.0, "pz"))?;
        shopping_plan::undo_merge(tx, alice, 1, &items)?;
        assert_eq!(candles(tx), (Some("8 pz".into()), Some("2 pz".into())));
        change(tx, 5, 40.0)
    })
    .unwrap();
    refused(&db, |tx| shopping_plan::undo_merge(tx, alice, 1, &undo));
}

/// Merges by hand stop where a correction does, and only pairs of the list are kept apart (DV-166,
/// DV-167).
#[test]
fn what_a_list_takes_by_hand_has_an_end() {
    let (_dir, db) = seeded();
    let alice = user(1);
    let foil = |tx: &Write<'_>, n: usize, q: f64| {
        shopping::add_item(tx, alice, 1, &format!("Foil {n}"), q, "g")
    };
    let [a, b, c] = db
        .write_blocking(|tx| {
            for (n, q) in [600_000.0, 400_000.0, 1.0].into_iter().enumerate() {
                foil(tx, n, q)?;
            }
            let items = shopping::load(tx, alice, 1)?.user_items;
            let new: Vec<_> = items.iter().rev().take(3).rev().collect();
            Ok([0, 1, 2].map(|n: usize| RowKey::UserItem(new[n].id)))
        })
        .unwrap();
    db.write_blocking(|tx| shopping_plan::merge(tx, alice, 1, a, b))
        .unwrap();
    refused(&db, |tx| shopping_plan::merge(tx, alice, 1, a, c));
    refused(&db, |tx| {
        shopping_plan::merge(tx, alice, 1, RowKey::Ingredient(5), a)
    });
    db.write_blocking(|tx| {
        let before = shopping::load(tx, alice, 1)?.kept_apart;
        for (x, y) in [(a, a), (a, b), (RowKey::Ingredient(99_999), c)] {
            shopping::keep_apart(tx, alice, 1, x, y)?; // `b` is merged by now
        }
        assert_eq!(shopping::load(tx, alice, 1)?.kept_apart, before);
        shopping::keep_apart(tx, alice, 1, c, a)?;
        assert!(
            shopping::load(tx, alice, 1)?
                .kept_apart
                .contains(&a.pair(c))
        );
        Ok(())
    })
    .unwrap();
}

/// DV-51: what was changed by hand stays when the list is worked out again, also by a merge.
#[test]
fn changes_by_hand_outlive_a_new_list() {
    let (_dir, db) = seeded();
    let alice = user(1);
    db.write_blocking(|tx| {
        let rows = |ids: [i64; 3]| ids.map(|id| row(tx, id));
        // A row Go wrote: the 20 g more than it had.
        change(tx, 1, 120.0)?;
        shopping_plan::generate(tx, alice, 1)?;
        assert_eq!(row(tx, 1), Some((272.5, false)));

        // 195 g of rice and 50 typed; 100 g of the 165 of brown rice are at home.
        assert!(shopping::add_item(tx, alice, 1, "Rice", 50.0, "g")?);
        let have = [(RowKey::Ingredient(6), Have::Some(100.0, "g".into()))];
        shopping::apply_at_home(tx, alice, 1, &have)?;
        let want = [
            Some((272.5, false)),
            Some((245.0, false)),
            Some((65.0, false)),
        ];
        for _ in 0..2 {
            shopping_plan::generate(tx, alice, 1)?;
            assert_eq!(rows([1, 5, 6]), want);
        }
        let (rice, brown) = (RowKey::Ingredient(5), RowKey::Ingredient(6));
        let undo = shopping_plan::merge(tx, alice, 1, rice, brown)?;
        // The meals need 360 g of the two.
        assert_eq!(rows([1, 5, 6]), [want[0], Some((310.0, false)), None]);
        change(tx, 5, 320.0)?;
        shopping_plan::undo_merge(tx, alice, 1, &undo)?;
        assert_eq!(rows([1, 5, 6]), [want[0], Some((255.0, false)), want[2]]);
        change(tx, 5, 245.0)?;

        // Two weeks of the same, and back.
        shopping_plan::show(tx, alice, MONDAY, Some(2))?;
        shopping_plan::show(tx, alice, MONDAY, Some(1))?;
        assert_eq!(rows([1, 5, 6]), want);

        // The meals need 25 g of brown rice, less than there is at home, and then 1680: what they
        // need is shown, and nothing is set aside.
        for (grams, need) in [(10.0, 25.0), (700.0, 1680.0)] {
            weeks::update_item(tx, alice, 15, grams, "g")?;
            shopping_plan::generate(tx, alice, 1)?;
            assert_eq!(row(tx, 6), Some((need, false)));
        }
        // Set aside by the user, it stays so whatever the meals need.
        shopping::apply_at_home(tx, alice, 1, &[(brown, Have::All)])?;
        weeks::update_item(tx, alice, 15, 10.0, "g")?;
        shopping_plan::generate(tx, alice, 1)?;
        assert_eq!(row(tx, 6), Some((25.0, true)));

        // Without meals only what was typed stays, and can still change.
        planning::reset(tx, alice, MONDAY)?;
        shopping_plan::generate(tx, alice, 1)?;
        assert_eq!(rows([1, 5, 6]), [None, Some((50.0, false)), None]);
        change(tx, 5, 80.0)?;
        shopping_plan::generate(tx, alice, 1)?;
        assert_eq!(row(tx, 5), Some((80.0, false)));
        Ok(())
    })
    .unwrap();
}

/// DV-51: a correction made before does not take away what was typed.
#[test]
fn a_correction_does_not_take_what_was_typed() {
    let (_dir, db) = seeded();
    let alice = user(1);
    db.write_blocking(|tx| {
        shopping_plan::generate(tx, alice, 1)?;
        // 195 g of rice and 165 of brown rice: both corrected down, then 50 typed.
        change(tx, 5, 100.0)?;
        change(tx, 6, 65.0)?;
        assert!(shopping::add_item(tx, alice, 1, "Rice", 50.0, "g")?);
        assert!(shopping::add_item(tx, alice, 1, "Brown rice", 50.0, "g")?);

        // The correction would take the 25 g and the 50 typed: both count.
        weeks::update_item(tx, alice, 15, 10.0, "g")?;
        shopping_plan::generate(tx, alice, 1)?;
        assert_eq!(row(tx, 6), Some((75.0, false)));

        planning::reset(tx, alice, MONDAY)?;
        shopping_plan::generate(tx, alice, 1)?;
        let typed = Some((50.0, false));
        assert_eq!((row(tx, 5), row(tx, 6)), (typed, typed));
        Ok(())
    })
    .unwrap();
}

/// DV-51: an undo gives back two differences that a merge cancelled out.
#[test]
fn an_undo_gives_back_differences_that_cancel_out() {
    let (_dir, db) = seeded();
    let alice = user(1);
    db.write_blocking(|tx| {
        shopping_plan::generate(tx, alice, 1)?;
        // 20 g more of rice, 20 g less of brown rice.
        change(tx, 5, 215.0)?;
        change(tx, 6, 145.0)?;
        let (rice, brown) = (RowKey::Ingredient(5), RowKey::Ingredient(6));
        let undo = shopping_plan::merge(tx, alice, 1, rice, brown)?;
        assert_eq!(row(tx, 5), Some((360.0, false)));
        shopping_plan::undo_merge(tx, alice, 1, &undo)?;
        let want = (Some((215.0, false)), Some((145.0, false)));
        assert_eq!((row(tx, 5), row(tx, 6)), want);
        Ok(())
    })
    .unwrap();
}

/// DV-51: a merge that drops two reductions, undone at once, does not take from the row kept.
#[test]
fn an_undo_after_dropped_reductions_leaves_the_kept_row_enough() {
    let (_dir, db) = seeded();
    let alice = user(1);
    db.write_blocking(|tx| {
        shopping_plan::generate(tx, alice, 1)?;
        // Rice lowered by 175 g, brown rice raised by 50: then the meals shrink.
        change(tx, 5, 20.0)?;
        change(tx, 6, 215.0)?;
        for item in [13, 15] {
            weeks::update_item(tx, alice, item, 10.0, "g")?;
        }
        let (rice, brown) = (RowKey::Ingredient(5), RowKey::Ingredient(6));
        let undo = shopping_plan::merge(tx, alice, 1, rice, brown)?;
        shopping_plan::undo_merge(tx, alice, 1, &undo)?;
        assert_eq!(
            (row(tx, 5), row(tx, 6)),
            (Some((25.0, false)), Some((75.0, false)))
        );
        Ok(())
    })
    .unwrap();
}

/// An undo of two ingredients sent twice is refused: it would count the differences twice.
#[test]
fn an_undo_of_two_ingredients_works_once() {
    let (_dir, db) = seeded();
    let alice = user(1);
    let undo = db
        .write_blocking(|tx| {
            shopping_plan::generate(tx, alice, 1)?;
            change(tx, 6, 145.0)?;
            let (rice, brown) = (RowKey::Ingredient(5), RowKey::Ingredient(6));
            let undo = shopping_plan::merge(tx, alice, 1, rice, brown)?;
            shopping_plan::undo_merge(tx, alice, 1, &undo)?;
            // Merged and undone again, the rows are as before.
            let undo = shopping_plan::merge(tx, alice, 1, rice, brown)?;
            shopping_plan::undo_merge(tx, alice, 1, &undo)?;
            let want = (Some((195.0, false)), Some((145.0, false)));
            assert_eq!((row(tx, 5), row(tx, 6)), want);
            Ok(undo)
        })
        .unwrap();
    let again = refused(&db, |tx| shopping_plan::undo_merge(tx, alice, 1, &undo));
    assert!(matches!(again, Error::Invalid("merge")), "{again:?}");
}

/// After the pin of Go: a copy with nothing changed is not kept, nor two equal recipes.
#[test]
fn recipes_that_are_refused() {
    let (_dir, db) = seeded();
    let alice = user(1);
    let values = recipes::Values {
        name: "Kept",
        description: None,
        servings: 2,
        is_public: false,
    };
    let draft = refused(&db, |tx| recipes::update(tx, alice, 5, &values));
    assert!(
        matches!(&draft, Error::Draft(Some(same)) if same == "Pancakes"),
        "{draft:?}"
    );

    // One row more, and taking it away makes it equal to the other again.
    let item = db
        .write_blocking(|tx| {
            let (ingredient, quantity, unit) = (3, 10.0, "ml");
            let add = Edit::Add {
                ingredient,
                quantity,
                unit,
            };
            recipes::edit(tx, alice, 5, add)?;
            recipes::update(tx, alice, 5, &values)?;
            let full = recipes::get(tx, alice, 5)?;
            assert!(!full.recipe.is_draft);
            Ok(full.items.last().unwrap().id)
        })
        .unwrap();
    let same = refused(&db, |tx| recipes::edit(tx, alice, 5, Edit::Remove { item }));
    assert!(
        matches!(&same, Error::Same(other) if other == "Pancakes"),
        "{same:?}"
    );
    for name in ["", " ", "TOAST", &"n".repeat(201)] {
        refused(&db, |tx| recipes::duplicate(tx, alice, 3, name));
    }
    refused(&db, |tx| recipes::duplicate(tx, alice, 4, "Not hers"));
    // The bowl was eaten instead of the plan.
    let held = refused(&db, |tx| recipes::delete_all(tx, alice, &[1, 2]));
    assert!(
        matches!(&held, Error::Held(h) if h.iter().any(|h| h.day == "2026-12-23")),
        "{held:?}"
    );
}

#[test]
fn who_may_change_an_ingredient() {
    let (_dir, db) = seeded();
    let values = Values {
        name: "Changed",
        brand: None,
        unit: Unit::Gram,
        per_100: Macros::default(),
        unit_weight_g: None,
        default_quantity: None,
        micros: Default::default(),
    };
    let (alice, bread) = (user(1), 7); // of Bob
    let save = |owner, category| {
        db.write_blocking(|tx| {
            let saved =
                ingredients::save(tx, alice, owner, bread, &values, Some(category), &[1, 999])?;
            let category = categories::of_ingredients(tx, alice, &[bread])?[&bread].id;
            let name = ingredients::get(tx, bread)?.food.name;
            let allergens = categories::allergens_of(tx, &[bread])?;
            Ok((saved, category, name, allergens.len()))
        })
    };
    // Her category is hers to give, and nothing else.
    let kept = (false, 2, "Bread".into(), 0);
    assert_eq!(save(Owner::Unset, 2).unwrap(), kept);
    assert_eq!(save(Owner::Another, 2).unwrap(), kept);
    let changed = (true, 1, "Changed".into(), 1);
    assert_eq!(save(Owner::User, 1).unwrap(), changed);
    refused(&db, |tx| {
        ingredients::save(tx, alice, Owner::User, 1, &values, Some(3), &[])
    });
}

#[test]
fn numbers_out_of_range_are_refused() {
    let (_dir, db) = seeded();
    let me = user(1);
    for kg in [0.0, -1.0, 500.1, f64::NAN, f64::INFINITY] {
        refused(&db, |tx| weight::log(tx, me, MONDAY, kg, None));
    }
    for kcal in [0.9, 2000.1, f64::NAN] {
        refused(&db, |tx| workout::create_activity(tx, me, "Climb", kcal));
    }
    for name in ["  ", &"n".repeat(61)] {
        refused(&db, |tx| workout::create_activity(tx, me, name, 300.0));
    }
    for minutes in [0, -5, 721] {
        refused(&db, |tx| workout::log(tx, me, 1, MONDAY, minutes, "", None));
    }
    for estimate in [499.0, 8001.0, f64::NAN] {
        refused(&db, |tx| report::accept_estimate(tx, me, estimate));
    }
}

#[test]
fn a_workout_has_a_bounded_note_and_copies_a_bounded_day() {
    let (_dir, db) = seeded();
    let me = user(1);
    let day = date(2027, 3, 1);
    let next = date(2027, 3, 2);
    let long = "n".repeat(201);
    refused(&db, |tx| workout::log(tx, me, 1, day, 30, "", Some(&long)));
    db.write_blocking(|tx| {
        workout::log(tx, me, 1, day, 30, "", Some(&long[1..]))?;
        for minutes in 1..60 {
            workout::log(tx, me, 1, day, minutes, "", None)?;
        }
        assert_eq!(workout::copy_day(tx, me, day, next)?, 60);
        assert_eq!(workout::copy_day(tx, me, day, next)?, 40);
        assert_eq!(workout::copy_day(tx, me, day, next)?, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_new_account_is_set_up() {
    let (_dir, db) = seeded();
    let (bob, today) = (user(2), date(2027, 2, 3));
    db.write_blocking(|tx| {
        let form = Form {
            weight_kg: "80,5",
            height_cm: "180",
            birth_year: "1990",
            sex: "M",
            activity: "moderate",
            kcal: "2500",
            ..Default::default()
        };
        onboarding::targets(tx, bob, &form)?;
        onboarding::body(tx, bob, &form, today)?;
        let p = users::get(tx, bob)?.profile;
        assert_eq!((p.weight_kg, p.targets.kcal), (Some(80.5), Some(2500.0)));
        // Mifflin-St Jeor, at 37 years: 805 + 1125 - 185 + 5.
        assert_eq!(p.bmr, Some(1750.0));
        assert!((p.bmi.unwrap() - 24.845_679).abs() < 1e-6);

        // The template fills the week of today, and does not a second time; that of another never.
        onboarding::first_week(tx, bob, 1, today)?;
        assert_eq!(weeks::find(tx, bob, today)?, None);
        for _ in 0..2 {
            onboarding::first_week(tx, bob, 2, today)?;
            let week = weeks::find(tx, bob, today)?.unwrap();
            assert_eq!(weeks::count_meals(tx, bob, week.id)?, 7);
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_metabolic_rate_follows_the_years() {
    let (_dir, db) = seeded();
    let bob = user(2);
    db.write_blocking(|tx| {
        let form = Form {
            weight_kg: "80",
            height_cm: "180",
            birth_year: "1990",
            sex: "M",
            activity: "moderate",
            ..Default::default()
        };
        onboarding::body(tx, bob, &form, date(2026, 12, 23))?;
        // Saved at 36 years: 800 + 1125 - 180 + 5. Five years later, 25 kcal less (DV-60).
        for (year, bmr) in [(2026, 1750.0), (2031, 1725.0)] {
            let stats = report::stats(tx, bob, date(year, 12, 23))?;
            assert_eq!(stats.tdee.by_formula, bmr * 1.55, "{year}");
        }
        assert_eq!(users::get(tx, bob)?.profile.bmr, Some(1750.0));
        Ok(())
    })
    .unwrap();
}

#[test]
fn the_report_puts_together_the_last_weeks() {
    let (_dir, db) = seeded();
    db.read_blocking(|c| {
        let stats = report::stats(c, user(1), date(2026, 12, 23))?;
        assert_eq!(stats.weeks[0].monday, date(2026, 10, 5));
        let last = stats.weeks.last().unwrap();
        assert_eq!((last.monday, last.days_logged), (MONDAY, 4));
        assert_eq!(
            (last.workouts, last.workout_kcal, last.water_ml),
            (2, 497.3, 750)
        );
        // 300 ml of Sunday are of the week before.
        assert_eq!(stats.weeks[10].water_ml, 300);
        let kg: Vec<_> = stats.weights.iter().map(|w| w.weight_kg).collect();
        assert_eq!(kg, [71.0, 70.55]);
        // The current week is not over yet (DV-55).
        let measured: Vec<_> = stats.tdee.weeks.iter().map(|w| w.0).collect();
        assert_eq!(measured, [date(2026, 12, 14)]);
        // Three days have passed (DV-58).
        assert_eq!(last.water_l_per_day(), 0.25);
        assert!(stats.by_meal.iter().any(|(name, ..)| name == "Breakfast"));
        Ok(())
    })
    .unwrap();
}

/// The weigh-in of the next Monday, not come yet, still measures the last week (DV-53); the page
/// does not show it.
#[test]
fn the_report_loads_all_the_weigh_ins_that_measure() {
    let (_dir, db) = seeded();
    let bob = user(2);
    // Read on a Wednesday: the Monday of the week before, and the one after the current week.
    let (last_monday, next_monday) = (date(2027, 1, 25), date(2027, 2, 8));
    db.write_blocking(|tx| {
        let week = weeks::open(tx, bob, last_monday)?.id;
        let meal = weeks::add_meal(tx, bob, week, 0, "Lunch", "", "")?;
        let food = food(tx, bob, "Bread", None)?;
        weeks::add_item(tx, bob, meal, FoodId::Ingredient(food), 100.0, "g")?;
        weight::log(tx, bob, last_monday, 80.0, None)?;
        weight::log(tx, bob, next_monday, 79.0, None)?;
        let stats = report::stats(tx, bob, date(2027, 2, 3))?;
        let measured = stats.tdee.weeks.last().map(|(day, w)| (*day, w.end_weight));
        assert_eq!(measured, Some((last_monday, 79.5)));
        // The seed has one older weigh-in of Bob.
        let shown: Vec<_> = stats.weights.iter().map(|w| w.weight_kg).collect();
        assert_eq!(shown, [90.0, 80.0]);
        Ok(())
    })
    .unwrap();
}

#[test]
fn an_exported_week_comes_back() {
    let (_dir, db) = seeded();
    let alice = user(1);
    db.write_blocking(|tx| {
        let odd = food(tx, alice, "Nuts, \"mixed\"", None)?;
        let meal = weeks::add_meal(tx, alice, 2, 6, "Snack", "", "")?;
        weeks::add_item(tx, alice, meal, FoodId::Ingredient(odd), 12.346, "g")?;
        let file = export::week_csv(tx, alice, MONDAY)?;
        assert!(
            file.contains("Domenica,Snack,ingrediente,\"Nuts, \"\"mixed\"\"\",12.35,g,"),
            "{file}"
        );

        // Into a week with the same meals and no food.
        weeks::add_meal(tx, alice, 3, 6, "SNACK", "", "")?;
        let file = export::read_week(tx, alice, &file, export::MAX_TIME)?.unwrap();
        let got = export::import_week(tx, alice, FREE, &file)?;
        assert_eq!((got.count, got.missing_ingredients.len()), (1, 0));
        assert!(got.missing_meals.contains(&"lunedi/Breakfast".into()));
        let days = weeks::load(tx, alice, 3)?;
        assert_eq!(days[6][0].items[0].quantity, 12.35);

        // No week is made for a file whose meals are not there.
        let got = export::import_week(tx, alice, NEVER, &file)?;
        assert_eq!((got.count, weeks::find(tx, alice, NEVER)?), (0, None));
        Ok(())
    })
    .unwrap();
}

/// DV-208: a spreadsheet runs no name, and the import finds the food and the meal again.
#[test]
fn no_cell_is_a_formula() {
    let (_dir, db) = seeded();
    let alice = user(1);
    db.write_blocking(|tx| {
        let names = [
            "=HYPERLINK(\"http://x.example\")",
            "+1",
            "-1",
            "@SUM(1)",
            "'=1",
            "\u{ff1d}1",
            "Pasta;=cmd|'/C calc'!A0;x",
            "Pasta; \"' +1",
            "Pasta;'=1",
            "Pasta;;''@1",
            "Pasta\t=1",
            "Pasta\r=1",
            "Pasta\n-1",
            "Pasta\r\n\u{ff0b}1",
            " \u{a0}=1;2",
        ];
        for name in names {
            let odd = food(tx, alice, name, None)?;
            for week in [2, 3] {
                let meal = weeks::add_meal(tx, alice, week, 6, name, "", "")?;
                if week == 2 {
                    weeks::add_item(tx, alice, meal, FoodId::Ingredient(odd), 5.0, "g")?;
                }
            }
        }
        weeks::add_reminder(tx, alice, 2, 6, "=2", "", "08:00", "")?;
        // Not a formula: it stays as it is.
        for name in ["'Nduja", "Pasta;'x=1"] {
            let plain = food(tx, alice, name, None)?;
            let meal = weeks::add_meal(tx, alice, 2, 6, name, "", "")?;
            weeks::add_item(tx, alice, meal, FoodId::Ingredient(plain), 5.0, "g")?;
            weeks::add_meal(tx, alice, 3, 6, name, "", "")?;
        }

        let text = export::week_csv(tx, alice, MONDAY)?;
        assert!(text.contains("Domenica,'=2,promemoria,'=2,"), "{text}");
        assert!(
            text.contains("Domenica,'Nduja,ingrediente,'Nduja,"),
            "{text}"
        );
        for row in nutreek_domain::csv::read(&text).unwrap() {
            for cell in row {
                for part in cell.split([';', '\t', '\r', '\n']) {
                    let part = part.trim_start_matches([' ', '\u{a0}', '"']);
                    let formula = part.starts_with(['=', '+', '-', '@', '\u{ff1d}', '\u{ff0b}']);
                    assert!(!formula, "{cell:?}");
                }
            }
        }
        let file = export::read_week(tx, alice, &text, export::MAX_TIME)?.unwrap();
        let got = export::import_week(tx, alice, FREE, &file)?;
        assert_eq!((got.count, got.missing_ingredients), (17, vec![]));
        // The week of the seed has meals that the other has not.
        let odd = |meal: &String| meal.starts_with("domenica/");
        assert!(
            !got.missing_meals.iter().any(odd),
            "{:?}",
            got.missing_meals
        );
        Ok(())
    })
    .unwrap();
}

/// DV-210: the rows and the names of a file have an end, and so has a quantity.
#[test]
fn an_import_has_an_end() {
    let (_dir, db) = seeded();
    let read = |rows: usize, names: usize| {
        let mut text = "day,meal,kind,name,quantity,unit\n".to_owned();
        for i in 0..rows {
            text += &format!("Lunedi,Lunch,ingrediente,Food {},5,g\n", i % names);
        }
        db.read_blocking(|c| export::read_week(c, user(1), &text, export::MAX_TIME))
    };
    for (rows, names, ok) in [
        (export::MAX_ROWS, 1, true),
        (export::MAX_ROWS + 1, 1, false),
        (export::MAX_NAMES, export::MAX_NAMES, true),
        (export::MAX_NAMES + 1, export::MAX_NAMES + 1, false),
    ] {
        let got = read(rows, names);
        let full = matches!(got, Ok(Err(export::Unread::TooLong)));
        assert!(
            matches!(got, Ok(Ok(_))) == ok && full != ok,
            "{rows} rows, {names} names"
        );
    }
    // Of 60,000 bytes: SQLite would refuse to search for it.
    let long = "é".repeat(30_000);
    let text = format!("day,meal,kind,name,quantity,unit\nLunedi,Lunch,ingrediente,{long},5,g\n");
    let read = |max| {
        db.read_blocking(|c| export::read_week(c, user(1), &text, max))
            .unwrap()
    };
    let file = read(export::MAX_TIME).unwrap();
    let got = db
        .write_blocking(|tx| export::import_week(tx, user(1), MONDAY, &file))
        .unwrap();
    assert_eq!((got.count, got.missing_ingredients), (0, vec![long]));
    // One that could be searched for, when the time is over.
    let text = "day,meal,kind,name,quantity,unit\nLunedi,Lunch,ingrediente,Rice,5,g\n";
    let slow = db.read_blocking(|c| export::read_week(c, user(1), text, Duration::ZERO));
    assert_eq!(slow.unwrap().unwrap_err(), export::Unread::TooSlow);
    assert!(
        export::MAX_TIME < Duration::from_secs(5),
        "the wait of the next import"
    );
}

/// The meals of a template have an end (DV-206), and one is taken from its own template only (DV-207).
#[test]
fn the_meals_of_a_template() {
    let (_dir, db) = seeded();
    let alice = user(1);
    db.write_blocking(|tx| {
        let (a, b) = (
            templates::create(tx, alice, "A")?,
            templates::create(tx, alice, "B")?,
        );
        let first = templates::add_slot(tx, alice, a, -1, "Lunch")?;
        assert!(matches!(
            templates::remove_slot(tx, alice, b, first),
            Err(Error::NotFound(_))
        ));
        for _ in 1..templates::MAX_SLOTS {
            templates::add_slot(tx, alice, a, 0, "Lunch")?;
        }
        assert!(matches!(
            templates::add_slot(tx, alice, a, 1, "Lunch"),
            Err(Error::TooMany(_))
        ));
        templates::add_slot(tx, alice, b, 1, "Lunch")?;
        templates::remove_slot(tx, alice, a, first)?;
        templates::add_slot(tx, alice, a, 1, "Lunch").map(drop)
    })
    .unwrap();
}

/// The names are looked for before the write, which only adds the rows.
#[test]
fn an_import_searches_on_a_connection_that_reads() {
    let (_dir, db) = seeded();
    let alice = user(1);
    let mut text = "day,meal,kind,name,quantity,unit\n".to_owned();
    for name in ["Nuts", "rice", "Nuts", "Rice"] {
        text += &format!("Lunedi,Lunch,ingrediente,{name},5,g\n");
    }
    let nuts = db
        .write_blocking(|tx| food(tx, alice, "Nuts", None))
        .unwrap();
    let file = db
        .read_blocking(|c| export::read_week(c, alice, &text, export::MAX_TIME))
        .unwrap()
        .unwrap();
    // One that is deleted in between is missing, and the others are added.
    let got = db.write_blocking(|tx| {
        ingredients::delete_unused(tx, vec![nuts])?;
        // Without a name to find: the write does not search again.
        tx.execute("UPDATE ingredients SET name = 'Renamed' WHERE id = 5", [])?;
        export::import_week(tx, alice, MONDAY, &file)
    });
    let got = got.unwrap();
    assert_eq!(
        (got.count, got.missing_ingredients),
        (2, vec!["Nuts".into()])
    );
    let added =
        "SELECT count(*) FROM meal_items WHERE meal_id = 11 AND ingredient_id = 5 AND quantity = 5";
    assert_eq!(count(&db, added), 2);
}

/// OQ-19, DV-31: who the database cannot vouch for does not get in.
#[tokio::test]
async fn premium_features_close_when_the_database_does_not_answer() {
    let (_dir, db) = seeded();
    let (alice, bob) = (user(1), user(2));
    let now: Timestamp = "2026-12-24T10:00:00Z".parse().unwrap();
    let key = db
        .write(move |tx| {
            subscriptions::grant(tx, alice, "manual", None, "", "")?;
            let key = features::list(tx)?[0].key.clone();
            features::set_enabled(tx, &key, true)?;
            features::set_premium(tx, &key, true)?;
            Ok(key)
        })
        .await
        .unwrap();
    let gate = Arc::new(Gate::new(true));
    let has = async |user, at| gate.allows(&db, user, false, &key, at).await;
    assert!(has(Some(alice), now).await);
    assert!(!has(Some(bob), now).await && !has(None, now).await);

    // The list is kept for a minute, unless an administrator changes it.
    let free = key.clone();
    db.write(move |tx| features::set_premium(tx, &free, false))
        .await
        .unwrap();
    let after = |s| now + SignedDuration::from_secs(s);
    assert!(!has(Some(bob), after(59)).await);
    assert!(has(Some(bob), after(60)).await);
    let premium = key.clone();
    db.write(move |tx| features::set_premium(tx, &premium, true))
        .await
        .unwrap();
    gate.forget();
    assert!(!has(Some(bob), after(60)).await);

    // The subscriptions cannot be read, then the features neither.
    for table in ["subscriptions", "features"] {
        gate.forget();
        assert!(has(Some(alice), now).await, "before {table}");
        db.write(move |tx| Ok(tx.execute_batch(&format!("ALTER TABLE {table} RENAME TO away"))?))
            .await
            .unwrap();
        gate.forget();
        assert!(!has(Some(alice), now).await, "without {table}");
        assert!(gate.allows(&db, Some(bob), true, &key, now).await, "owner");
        let open = Arc::new(Gate::new(false));
        assert!(open.allows(&db, None, false, &key, now).await);
        db.write(move |tx| Ok(tx.execute_batch(&format!("ALTER TABLE away RENAME TO {table}"))?))
            .await
            .unwrap();
        // A failure is not kept.
        assert!(has(Some(alice), now).await, "after {table}");
    }
}
