//! Each service leaves the database as the Go app does. `oracle/services` makes states/states.json: the
//! rows each request changes, from the same states/seed.sql. The differences that are wanted have
//! their own tests in services.rs.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::{fresh, user};
use jiff::civil::{Date, date};
use nutreek_domain::nutrition::{Macros, Unit};
use nutreek_domain::profile::{self, Form};
use nutreek_store::household::{Eats, ItemForm};
use nutreek_store::ingredients::{Micros, Owner, Values};
use nutreek_store::recipes::Edit;
use nutreek_store::shopping::RowKey;
use nutreek_store::users::Setting;
use nutreek_store::*;
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde_json::Value;

/// As `isLeftOut` of the Go test: what may differ from one run to another.
fn is_left_out(table: &str, column: &str) -> bool {
    [
        "created_at",
        "updated_at",
        "assigned_at",
        "password_hash",
        "role",
    ]
    .contains(&column)
        || table == "shopping_list_items" && ["id", "sort_order"].contains(&column)
        // Go has no such columns (DV-51).
        || table == "shopping_list_items" && ["base_quantity", "typed_quantity"].contains(&column)
}

/// The rows that differ on purpose: the scenario, those of Go and those here.
const DIFFERENT: [(&str, &[&str], &[&str]); 7] = [
    // DV-210: a quantity the editors refuse is skipped.
    (
        "import week",
        &[
            "+ meal_items id=34 meal_id=11 ingredient_id=5 quantity=99999999f sort_order=2 quantity_unit='g' owner_skip=0",
        ],
        &[],
    ),
    // DV-204: a copy is private, whatever its source is.
    (
        "recipe duplicate",
        &["+ recipes id=8 user_id=1 name='My toast' servings=1 is_public=1 is_draft=1"],
        &["+ recipes id=8 user_id=1 name='My toast' servings=1 is_public=0 is_draft=1"],
    ),
    // DV-80: the id is not given again.
    ("account delete", &[], &["+ retired_user_ids id=1"]),
    // DV-194: a wrong field of the setup leaves what is saved, and does not empty it.
    (
        "onboarding body",
        &[
            r#"+ users id=1 email='alice@x.example' display_name='Alice "A" <&>' weight_kg=80f target_kcal=2000f water_target_ml=2000 locale='' shopping_group='none' keep_awake=0 show_meal_times=1 off_rank=0 off_enabled=1 prices_notice_hidden=0 workouts_in_goal=0 show_recipe_photos=1"#,
        ],
        &[
            r#"+ users id=1 email='alice@x.example' display_name='Alice "A" <&>' weight_kg=80f height_cm=180f target_kcal=2000f water_target_ml=2000 locale='' shopping_group='none' keep_awake=0 show_meal_times=1 off_rank=0 off_enabled=1 prices_notice_hidden=0 workouts_in_goal=0 show_recipe_photos=1"#,
        ],
    ),
    (
        "onboarding targets",
        &[
            r#"+ users id=1 email='alice@x.example' display_name='Alice "A" <&>' weight_kg=70.5f target_kcal=1900f target_carbs=0f water_target_ml=2000 locale='' shopping_group='none' keep_awake=0 show_meal_times=1 off_rank=0 off_enabled=1 prices_notice_hidden=0 workouts_in_goal=0 show_recipe_photos=1"#,
        ],
        &[
            r#"+ users id=1 email='alice@x.example' display_name='Alice "A" <&>' weight_kg=70.5f target_kcal=1900f target_protein=120f target_carbs=0f water_target_ml=2000 locale='' shopping_group='none' keep_awake=0 show_meal_times=1 off_rank=0 off_enabled=1 prices_notice_hidden=0 workouts_in_goal=0 show_recipe_photos=1"#,
        ],
    ),
    // DV-49: a piece of 50 g that the Kid eats is 50 g of rice, not 1.
    (
        "shopping merge pieces weight",
        &[
            "+ shopping_list_items shopping_list_id=1 ingredient_id=5 total_quantity=488.5f checked=0 ignored=0",
            "+ shopping_list_shares shopping_list_id=1 ingredient_id=5 person_id=2 quantity=76f",
        ],
        &[
            "- household_item_quantities person_id=2 meal_item_id=14 quantity=1f",
            "+ household_item_quantities person_id=2 meal_item_id=14 quantity=50f",
            "+ shopping_list_items shopping_list_id=1 ingredient_id=5 total_quantity=537.5f checked=0 ignored=0",
            "+ shopping_list_shares shopping_list_id=1 ingredient_id=5 person_id=2 quantity=125f",
        ],
    ),
    // DV-52: the pancakes of 16 December have 33.3 g of oats and no egg, not 50 g and 50 g.
    (
        "shopping two weeks",
        &[
            "+ shopping_list_items shopping_list_id=3 ingredient_id=1 total_quantity=485f checked=0 ignored=0",
            "+ shopping_list_items shopping_list_id=3 ingredient_id=2 total_quantity=450f checked=0 ignored=0",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=1 person_id=0 quantity=210f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=1 person_id=1 quantity=160f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=1 person_id=2 quantity=115f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=2 person_id=0 quantity=200f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=2 person_id=1 quantity=150f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=2 person_id=2 quantity=100f",
        ],
        &[
            "+ shopping_list_items shopping_list_id=3 ingredient_id=1 total_quantity=447.42499999999995f checked=0 ignored=0",
            "+ shopping_list_items shopping_list_id=3 ingredient_id=2 total_quantity=337.5f checked=0 ignored=0",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=1 person_id=0 quantity=193.3f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=1 person_id=1 quantity=147.475f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=1 person_id=2 quantity=106.65f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=2 person_id=0 quantity=150f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=2 person_id=1 quantity=112.5f",
            "+ shopping_list_shares shopping_list_id=3 ingredient_id=2 person_id=2 quantity=75f",
        ],
    ),
];

/// The rows of a table as `dump` of the Go test prints them.
fn dump(c: &Connection, tables: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for table in tables {
        let mut stmt = c.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns: Vec<String> = stmt.column_names().map(Into::into).collect();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            let mut line = table.clone();
            for (i, column) in columns.iter().enumerate() {
                if is_left_out(table, column) {
                    continue;
                }
                line += &match row.get_ref(i).unwrap() {
                    ValueRef::Null => continue,
                    ValueRef::Integer(n) => format!(" {column}={n}"),
                    ValueRef::Real(n) => format!(" {column}={n}f"),
                    ValueRef::Text(t) => {
                        let text = std::str::from_utf8(t).unwrap().replace('\'', "''");
                        format!(" {column}='{text}'")
                    }
                    // As SQLite's quote() writes it, which the Go side uses.
                    ValueRef::Blob(b) => {
                        let hex: String = b.iter().map(|byte| format!("{byte:02X}")).collect();
                        format!(" {column}=X'{hex}'")
                    }
                };
            }
            assert!(out.insert(line), "two equal rows in {table}");
        }
    }
    out
}

const MONDAY: Date = date(2026, 12, 21);
const TUESDAY: Date = date(2026, 12, 22);
const FREE: Date = date(2026, 12, 28);
/// The list of the seed.
const LIST: i64 = 1;

/// What the service answered: a file, or why it refused.
type Answer = Result<Option<String>>;

fn done<T>(result: Result<T>) -> Answer {
    result.map(|_| None)
}

/// Merges, and takes the last merge back when `undo` says so.
fn merge(tx: &Write<'_>, rows: &[(&str, &str)], undo: bool) -> Answer {
    let me = user(1);
    let mut last = None;
    for (keep, drop) in rows {
        let [keep, drop] = [keep, drop].map(|key| RowKey::parse(key).unwrap());
        last = Some(shopping_plan::merge(tx, me, LIST, keep, drop)?);
    }
    if undo {
        shopping_plan::undo_merge(tx, me, LIST, &last.unwrap())?;
    }
    Ok(None)
}

fn save_profile(tx: &Write<'_>, form: &Form<'_>) -> Answer {
    match profile::read(form, 2026) {
        Ok(p) => done(users::save_profile(tx, user(1), &p)),
        Err(_) => Err(Error::Invalid("profile")),
    }
}

const CSV: &str = "day,meal,kind,name,quantity,unit
Lunedi,breakfast,ingrediente,rice,\"12,5\",g
 MARTEDI ,Dinner,ingrediente,Egg,2,pz
Martedi,Dinner,ingrediente,Rice,2,pz
Lunedi,Vitamin,ingrediente,Rice,5,g
Lunedi,Supper,ingrediente,Rice,5,g
Lunedi,Supper,ingrediente,Rice,6,g
Lunedi,Lunch,ingrediente,Caviar,5,g
Lunedi,Lunch,ricetta,Pancakes,1,porzioni
Lunedi,Lunch,ingrediente,Rice,-5,g
Someday,Lunch,ingrediente,Rice,5,g
Lunedi,Lunch,ingrediente,Rice,1e400,g
Lunedi,Lunch,ingrediente,Rice,NaN,g
Lunedi,Lunch,ingrediente,Rice,Inf,g
Lunedi,Lunch,ingrediente,Rice,99999999,kg
";

/// The service behind the requests of a scenario of the Go test.
fn call(tx: &Write<'_>, name: &str) -> Answer {
    let me = user(1);
    let people = |item, form: ItemForm<'_>| done(household::save_item(tx, me, MONDAY, item, &form));
    let edit = |recipe, change| done(recipes::edit(tx, me, recipe, change));
    let onboard = |form: Form<'_>| done(onboarding::body(tx, me, &form, TUESDAY));
    let values = |name, brand, macros: [f64; 4], default_quantity, fiber| Values {
        name,
        brand,
        unit: Unit::Gram,
        per_100: Macros {
            kcal: macros[0],
            protein: macros[1],
            carbs: macros[2],
            fat: macros[3],
        },
        unit_weight_g: None,
        default_quantity,
        micros: Micros {
            fiber,
            ..Default::default()
        },
    };
    match name {
        "week generate" => done(planning::generate(tx, me, FREE)),
        "week generate not empty" => done(planning::generate(tx, me, MONDAY)),
        "week template" => done(planning::apply_template(tx, me, FREE, 1)),
        "week template not empty" => done(planning::apply_template(tx, me, MONDAY, 1)),
        "week copy" => done(planning::copy_previous(tx, me, FREE)),
        "week copy not empty" => done(planning::copy_previous(tx, me, MONDAY)),
        "week reset" => done(planning::reset(tx, me, MONDAY)),
        "reminder" => {
            let week = weeks::open(tx, me, MONDAY)?.id;
            done(weeks::add_reminder(
                tx, me, week, 1, "Tablet", "half", "09:00", "",
            ))
        }

        "shopping generate" => done(shopping_plan::generate(tx, me, LIST)),
        "shopping two weeks" => {
            let from = date(2026, 12, 14);
            done(shopping_plan::show(tx, me, from, Some(2)))
        }
        "shopping more weeks" => done(shopping_plan::show(tx, me, MONDAY, Some(2))),
        "shopping weeks stay" => {
            shopping_plan::show(tx, me, MONDAY, Some(2))?;
            done(shopping_plan::show(tx, me, MONDAY, None))
        }
        "shopping merge plan" => merge(tx, &[("i5", "i6")], false),
        "shopping merge pieces" => merge(tx, &[("i2", "i4")], false),
        "shopping merge pieces weight" => merge(tx, &[("i5", "i2")], false),
        "shopping merge into row" => merge(tx, &[("i5", "u3")], false),
        "shopping merge items" => merge(tx, &[("u1", "u2")], false),
        "shopping merge refused" => merge(tx, &[("i5", "u1")], false),
        "shopping undo plan" => merge(tx, &[("i5", "i6")], true),
        "shopping undo chain" => merge(tx, &[("i5", "i6"), ("i1", "i5")], true),
        "shopping undo into row" => merge(tx, &[("i5", "u3")], true),
        "shopping undo items" => merge(tx, &[("u1", "u2")], true),

        "household people" => people(
            14,
            ItemForm {
                owner: Some(3.0),
                unit: Some("pz"),
                people: vec![(1, Eats::Quantity(2.0)), (2, Eats::Nothing)],
                ..Default::default()
            },
        ),
        "household auto" => people(
            10,
            ItemForm {
                people: vec![(1, Eats::Auto), (2, Eats::Auto)],
                ..Default::default()
            },
        ),
        "household unit" => people(
            14,
            ItemForm {
                owner: Some(120.0),
                unit: Some("g"),
                people: vec![(1, Eats::Quantity(2.0)), (2, Eats::Nothing)],
                ..Default::default()
            },
        ),
        "household owner skip" => people(
            10,
            ItemForm {
                owner: Some(60.0),
                skip_owner: true,
                unit: Some("g"),
                ..Default::default()
            },
        ),
        "household owner back" => people(
            17,
            ItemForm {
                owner: Some(3.0),
                unit: Some("pz"),
                ..Default::default()
            },
        ),
        "household bad number" => people(
            14,
            ItemForm {
                owner: Some(3.0),
                unit: Some("pz"),
                people: vec![(1, Eats::Quantity(f64::NAN))],
                ..Default::default()
            },
        ),

        "ingredient move" => done(ingredients::move_uses(tx, me, 1, 5)),
        "ingredient move pieces" => done(ingredients::move_uses(tx, me, 2, 4)),
        "ingredient move unit" => done(ingredients::move_uses(tx, me, 1, 3)),
        "ingredient create" => {
            let v = values("Barley", None, [354.0, 12.5, 73.0, 2.3], None, Some(17.0));
            done(ingredients::create(tx, me, &v, Some(1), &[1, 3]))
        }
        "ingredient save" => {
            let macros = [381.0, 13.5, 60.1, 7.0];
            let v = values("Oats", Some("Mill"), macros, Some(40.0), None);
            done(ingredients::save(
                tx,
                me,
                Owner::Unset,
                1,
                &v,
                Some(2),
                &[1],
            ))
        }

        "recipe add" => edit(
            1,
            Edit::Add {
                ingredient: 3,
                quantity: 150.0,
                unit: "ml",
            },
        ),
        "recipe update" => edit(
            1,
            Edit::Update {
                item: 2,
                quantity: 3.0,
                unit: "pz",
            },
        ),
        "recipe replace" => edit(
            1,
            Edit::Replace {
                item: 2,
                ingredient: 4,
            },
        ),
        "recipe remove" => edit(1, Edit::Remove { item: 2 }),
        "recipe draft" => edit(
            5,
            Edit::Update {
                item: 8,
                quantity: 3.0,
                unit: "pz",
            },
        ),
        "recipe duplicate" => done(recipes::duplicate(tx, me, 3, "My toast")),
        "recipe delete" => done(recipes::delete(tx, me, 5)),
        "recipe held" => done(recipes::delete(tx, me, 2)),
        "recipes held" => done(recipes::delete_all(tx, me, &[2, 5])),

        "profile" => save_profile(
            tx,
            &Form {
                weight_kg: "71,5",
                sex: "F",
                activity: "moderate",
                water_ml: "2500",
                kcal: "2100",
                carbs: "200",
                fat: "0",
                ..Default::default()
            },
        ),
        "profile refused" => save_profile(
            tx,
            &Form {
                weight_kg: "5",
                kcal: "2100",
                ..Default::default()
            },
        ),
        "profile NaN" => save_profile(
            tx,
            &Form {
                weight_kg: "NaN",
                kcal: "2100",
                ..Default::default()
            },
        ),
        "profile Inf" => save_profile(
            tx,
            &Form {
                weight_kg: "70",
                carbs: "Inf",
                ..Default::default()
            },
        ),
        "expenditure" => done(report::accept_estimate(tx, me, 2345.6)),
        "onboarding body" => {
            let form = Form {
                weight_kg: "70",
                height_cm: "180",
                kcal: "2000",
                ..Default::default()
            };
            save_profile(tx, &form)?;
            // Go empties what is wrong (DV-194).
            onboard(Form {
                weight_kg: "80",
                height_cm: "x",
                sex: "Q",
                activity: "nope",
                ..Default::default()
            })
        }
        "onboarding nothing" => {
            onboard(Form::default())?;
            onboarding::targets(tx, me, &Form::default())?;
            done(onboarding::template(tx, me, " "))
        }
        "onboarding targets" => {
            let form = Form {
                kcal: "1900",
                protein: "-1",
                carbs: "0",
                ..Default::default()
            };
            done(onboarding::targets(tx, me, &form))
        }
        "onboarding name" => done(onboarding::template(tx, me, " First ")),

        "settings" => {
            users::set_setting(tx, me, Setting::KeepAwake, true)?;
            users::set_setting(tx, me, Setting::ShowMealTimes, false)?;
            users::set_setting(tx, me, Setting::WorkoutsInGoal, true)?;
            users::set_setting(tx, me, Setting::ShowRecipePhotos, false)?;
            users::set_locale(tx, me, "it")?;
            done(shopping::set_grouping(tx, me, shopping::Grouping::Category))
        }
        "account delete" => done(users::delete(tx, me)),
        "meal time" => done(meal_times::set(tx, me, "Dinner", "19:30", "20:15")),
        "household add" => done(household::add(tx, me, " Aunt ", 1700.0)),
        "household edit" => done(household::update(tx, me, 1, "Uncle", 1650.0)),
        "household delete" => done(household::delete(tx, me, 1)),
        "household skip a meal" => done(household::set_skip(tx, me, 1, 10, true)),

        "weight again" => done(weight::log(tx, me, MONDAY, 69.9, None)),
        "weight" => done(weight::log(tx, me, TUESDAY, 70.2, Some("hi"))),
        "water" => done(water::log(tx, me, TUESDAY, 330)),
        "workout" => done(workout::log(tx, me, 2, TUESDAY, 50, "18:15", None)),
        "workout edit" => done(workout::update(tx, me, 1, 2, 20, "")),
        "workout copy" => done(workout::copy_day(tx, me, MONDAY, TUESDAY)),
        "activity create" => done(workout::create_activity(tx, me, "Climbing", 505.5)),

        "client add" => {
            assert_eq!(coach::add_client_by_email(tx, me, "bob@x.example")?, None);
            Ok(None)
        }
        "client self" | "client nobody" => {
            let who = if name == "client self" {
                "alice"
            } else {
                "nobody"
            };
            let refused = coach::add_client_by_email(tx, me, &format!("{who}@x.example"))?;
            assert!(refused.is_some());
            Ok(None)
        }

        "export week" => export::week_csv(tx, me, MONDAY).map(Some),
        "export user" | "export user without logs" => {
            if name != "export user" {
                for id in [1, 2] {
                    weight::delete(tx, me, id)?;
                    workout::delete(tx, me, id)?;
                }
                for day in [MONDAY, MONDAY, date(2026, 12, 20)] {
                    water::delete_last(tx, me, day)?;
                }
            }
            let now = "2026-12-24T10:00:00.5Z".parse().unwrap();
            export::user_json(tx, me, now).map(Some)
        }
        "import week" => {
            let file = export::read_week(tx, me, CSV, export::MAX_TIME)?.unwrap();
            let got = export::import_week(tx, me, MONDAY, &file)?;
            let want = export::Imported {
                count: 3,
                missing_meals: vec!["lunedi/Vitamin".into(), "lunedi/Supper".into()],
                missing_ingredients: vec!["Caviar".into()],
            };
            assert_eq!(got, want);
            Ok(None)
        }
        "import nonsense" => {
            let got = export::read_week(tx, me, "day,meal\nLunedi,\"Lunch\n", export::MAX_TIME)?;
            assert_eq!(got.unwrap_err(), export::Unread::NotCsv);
            Ok(None)
        }
        _ => panic!("no service for the scenario {name:?}"),
    }
}

/// The scenarios the services refuse; the rest must go through.
const REFUSED: [&str; 11] = [
    "week generate not empty",
    "week template not empty",
    "week copy not empty",
    "shopping merge refused",
    "household bad number",
    "ingredient move unit",
    "profile refused",
    "profile NaN",
    "profile Inf",
    "recipe held",
    "recipes held",
];

#[test]
fn the_services_change_what_go_changes() {
    let recorded: BTreeMap<String, Value> =
        serde_json::from_str(include_str!("states/states.json")).unwrap();
    assert!(recorded.len() > 50);
    // Every table a scenario of Go touches, and those it leaves alone: all but the machinery.
    let mut wrong = String::new();
    for (name, want) in &recorded {
        let (_dir, db) = fresh();
        db.write_blocking(|tx| Ok(tx.execute_batch(include_str!("states/seed.sql"))?))
            .unwrap();
        let tables: BTreeSet<String> = db
            .read_blocking(|c| {
                let sql = "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'off_%'
                           AND name NOT LIKE 'sqlite_%' AND name NOT IN ('goose_db_version', 'sessions')";
                let mut stmt = c.prepare(sql)?;
                Ok(stmt.query_map([], |r| r.get(0))?.collect::<std::result::Result<_, _>>()?)
            })
            .unwrap();
        let before = db.read_blocking(|c| Ok(dump(c, &tables))).unwrap();
        let answer = db.write_blocking(|tx| call(tx, name));
        let after = db.read_blocking(|c| Ok(dump(c, &tables))).unwrap();

        let refused = REFUSED.contains(&&**name);
        assert_eq!(answer.is_err(), refused, "{name}: {answer:?}");
        assert!(!refused || before == after, "{name} is refused, and writes");
        let gone = before.difference(&after).map(|row| format!("- {row}"));
        let new = after.difference(&before).map(|row| format!("+ {row}"));
        let got: BTreeSet<String> = gone.chain(new).collect();
        let changes = want["Changes"].as_array().unwrap().iter();
        let mut changes: BTreeSet<String> = changes.map(|c| c.as_str().unwrap().into()).collect();
        for (_, go, here) in DIFFERENT.iter().filter(|(scenario, ..)| scenario == name) {
            for row in *go {
                assert!(changes.remove(*row), "{name}: Go does not have {row}");
            }
            changes.extend(here.iter().map(ToString::to_string));
        }
        for (mark, rows) in [
            ("only here", got.difference(&changes)),
            ("only Go", changes.difference(&got)),
        ] {
            rows.for_each(|row| wrong += &format!("{name}, {mark}: {row}\n"));
        }

        if let Ok(Some(body)) = answer {
            // The time of the export.
            let go = want["Body"].as_str().unwrap();
            let mut go = go.replace("\"now\"", "\"2026-12-24T10:00:00Z\"");
            if name.starts_with("export user") {
                // DV-209: the draft of the user is there, the public recipe of another is not.
                let toast = go.find(r#",{"ID":3,"UserID":2,"#).unwrap();
                go.replace_range(toast..go.len() - "]}\n".len(), "");
                let draft = r#"{"ID":5,"UserID":1,"Name":"Pancakes again","Description":null,"Servings":2,"IsPublic":false,"IsDraft":true,"CreatedAt":"2026-12-01T10:00:00Z","UpdatedAt":"2026-12-01T10:00:00Z"},"#;
                go.insert_str(
                    go.find(r#"{"ID":2,"UserID":1,"Name":"Rice"#).unwrap(),
                    draft,
                );
            }
            if body != go {
                wrong += &format!("{name}\nhere: {body}\nGo:   {go}\n");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
