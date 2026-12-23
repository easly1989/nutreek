//! The small rules the oracle has no vector for: their Go code is bound to a form or to the
//! database. The values are those of docs/porting-plan/specs.

use std::collections::{HashMap, HashSet};

use nutreek_domain::household::{MAX_PEOPLE, OwnerChange, bar, by_hand, owner_change};
use nutreek_domain::nutrition::{Food, Ingredient, Macros, MealItem, Unit};
use nutreek_domain::progress::{Targets, Water, is_water};
use nutreek_domain::shopping::{self, Row, RowKey};
use nutreek_domain::stores::{self, Measure};
use nutreek_domain::{body, json, tdee};

const GRAM: Measure = Measure::Unit(Unit::Gram);

fn egg(unit_weight_g: Option<f64>) -> Ingredient {
    Ingredient {
        id: 3,
        name: "Uova".to_owned(),
        unit: Unit::Gram,
        per_100: Macros::default(),
        unit_weight_g,
    }
}

/// R-19: what the owner typed in the dialog.
#[test]
fn the_owner_changes_a_row() {
    use OwnerChange::{Nothing, Save, Skip};
    let save = |quantity, skip| Save { quantity, skip };
    // Stored quantity and "does not eat it", then what was typed: number, switch, new unit.
    for (stored, skipped, typed, skip, new_unit, want) in [
        (100.0, false, None, false, true, Nothing),
        (100.0, false, Some(100.004), false, false, Nothing),
        (
            100.0,
            false,
            Some(100.01),
            false,
            false,
            save(100.01, false),
        ),
        (100.0, false, Some(100.0), false, true, save(100.0, false)),
        (100.0, false, Some(0.0), false, false, Skip),
        (100.0, false, None, true, false, Skip),
        (100.0, false, Some(100.0), true, false, Skip),
        (100.0, false, Some(80.0), true, false, save(80.0, true)),
        (100.0, true, Some(100.0), true, false, Nothing),
        (100.0, true, Some(100.0), false, false, save(100.0, false)),
        (100.0, true, None, false, false, Nothing),
        (0.0, false, Some(0.0), false, false, Nothing),
    ] {
        let item = MealItem {
            id: 1,
            food: Food::Ingredient(egg(None)),
            quantity: stored,
            pieces: false,
            owner_skip: skipped,
        };
        let got = owner_change(&item, typed, skip, new_unit);
        assert_eq!(got, want, "{stored} {skipped} {typed:?} {skip} {new_unit}");
    }
}

#[test]
fn people_of_the_household() {
    assert_eq!(MAX_PEOPLE, 6);
    // The automatic quantity, as the form shows it, is not a choice of the user.
    assert_eq!(by_hand(33.33, 33.333), None);
    assert_eq!(by_hand(33.34, 33.333), Some(33.34));
    assert_eq!(by_hand(0.0, 33.333), Some(0.0));
    for (kcal, target, want) in [
        (999.0, 1000.0, (99, false)),
        (1050.0, 1000.0, (100, false)),
        (1050.1, 1000.0, (100, true)),
        (500.0, 0.0, (0, false)),
        (-10.0, 1000.0, (-1, false)),
    ] {
        assert_eq!(bar(kcal, target), want, "{kcal} of {target}");
    }
}

/// R-07, R-08, R-38, R-39.
#[test]
fn limits_of_the_diary() {
    for (kg, web, api) in [
        (0.0, false, false),
        (0.1, true, true),
        (499.9, true, true),
        (500.0, false, true),
        (500.1, false, false),
        (f64::NAN, false, false),
    ] {
        assert_eq!(
            (body::is_weight(kg), body::is_api_weight(kg)),
            (web, api),
            "{kg}"
        );
    }
    for (estimate, want) in [
        (499.9, None),
        (500.0, Some(500.0)),
        (2000.5, Some(2001.0)),
        (8000.0, Some(8000.0)),
        (8000.1, None),
        (f64::NAN, None),
    ] {
        assert_eq!(tdee::accepted_target(estimate), want, "{estimate}");
    }
    assert_eq!([0, 1, 3000, 3001].map(is_water), [false, true, true, false]);
    let water = Water::new(1500, 0);
    assert_eq!(
        (water.target_ml, water.pct(), water.reached()),
        (2000, 75, false)
    );
    let water = Water::new(1500, 1000);
    assert_eq!(
        (water.target_ml, water.pct(), water.reached()),
        (1000, 100, true)
    );

    let goals = Targets {
        kcal: Some(2000.0),
        protein: Some(120.0),
        carbs: None,
        fat: None,
    };
    let raised = goals.raised_by(350.5);
    assert_eq!((raised.kcal, raised.protein), (Some(2350.5), Some(120.0)));
    assert_eq!(goals.raised_by(0.0).kcal, Some(2000.0));
    let none = Targets {
        kcal: None,
        ..goals
    };
    assert_eq!(none.raised_by(350.5).kcal, None);
}

/// R-17: items added by hand, corrections and the user's own order.
#[test]
fn typed_shopping_rows() {
    assert_eq!(shopping::typed_unit("pz"), Measure::Pieces);
    assert_eq!(shopping::typed_unit("kg"), GRAM);
    let long = "è".repeat(200);
    assert_eq!(
        shopping::typed_description(&format!(" {long} ")),
        Some(&*long)
    );
    assert_eq!(shopping::typed_description(&format!("{long}x")), None);
    assert_eq!(shopping::typed_description("  "), None);

    for (q, unit, weight, want) in [
        (3.0, Measure::Pieces, Some(60.0), Some(180.0)),
        (3.0, Measure::Pieces, None, None),
        (1_000_000.0, GRAM, None, Some(1_000_000.0)),
        (1_000_000.1, GRAM, None, None),
        (0.0, GRAM, None, None),
    ] {
        assert_eq!(
            shopping::correction(q, unit, &egg(weight)),
            want,
            "{q} {unit}"
        );
    }

    let row = |key, weight| Row {
        key,
        id: 1,
        name: "Uova".to_owned(),
        ingredient: matches!(key, RowKey::Ingredient(_)).then(|| egg(weight)),
        quantity: Some((100.0, GRAM)),
        checked: false,
        ignored: false,
        category: None,
    };
    let (meals, manual) = (RowKey::Ingredient(3), RowKey::Manual(8));
    let rows = [row(manual, None), row(meals, Some(60.0))];
    let absorbed = |name, q, unit| shopping::absorbed_by(&rows, name, q, unit);
    assert_eq!(
        absorbed(" UOVA ", 2.0, Measure::Pieces),
        Some((meals, 120.0))
    );
    assert_eq!(absorbed("uova", 50.0, GRAM), Some((meals, 50.0)));
    assert_eq!(
        absorbed("uova", 50.0, Measure::Unit(Unit::Milliliter)),
        None
    );
    assert_eq!(absorbed("uovo", 50.0, GRAM), None);
    assert_eq!(absorbed("uova", 0.0, GRAM), None);

    // Unknown and repeated keys go; the placed rows not named follow in their old order.
    let keys = [4, 5, 6, 7].map(RowKey::Manual);
    let rows = keys.map(|key| row(key, None));
    let old = HashMap::from([(keys[0], 2), (keys[1], 1), (RowKey::Manual(99), 0)]);
    let got = shopping::new_order(&["u6", "u99", "x", "u6"], &rows, &old);
    assert_eq!(got, [keys[2], keys[1], keys[0]]);
}

/// R-16, R-25: how many rows are compared and how many products of a search are kept.
#[test]
fn long_lists_are_cut() {
    let rows = |n| -> Vec<Row> {
        let row = |id| Row {
            key: RowKey::Manual(id),
            id,
            name: "Uova".to_owned(),
            ingredient: None,
            quantity: Some((1.0, GRAM)),
            checked: false,
            ignored: false,
            category: None,
        };
        (0..n).map(row).collect()
    };
    let similar = |n| shopping::similar_rows(&rows(n), &HashSet::new(), &HashMap::new()).len();
    assert_eq!((similar(400), similar(401)), (200, 0));

    let product = r#"{"id":"1","name":"x","nutrition":{"kcal":1,"protein":1,"carbs":1,"fat":1}}"#;
    let answer = format!(r#"{{"products":[{}]}}"#, vec![product; 21].join(","));
    assert_eq!(
        stores::search(&json::parse(&answer).unwrap())
            .unwrap()
            .len(),
        20
    );
}
