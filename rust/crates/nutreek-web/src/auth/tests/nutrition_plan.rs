//! The nutrition plan: what Go does otherwise. The rest is in `compare.py`.

use nutreek_store::nutrition_plans::{
    self, MAX_FOODS, MAX_ITEMS, MAX_MEALS, MAX_VARIATIONS, MealType,
};
use nutreek_store::{FoodId, coach, ingredients, recipes, templates};

use super::account::{say, signed_in};
use super::*;

const PAGE: &str = "/piano-nutrizionale";
const ITEMS: &str = "/nutrizionista/items";
const MEALS: &str = "/nutrizionista/meal-types";
const VARIATIONS: &str = "/nutrizionista/variations";
const RICE: i64 = 90001;

/// Everything a change of a plan could touch.
fn state(app: &App) -> String {
    write(app, |tx| {
        let mut out = String::new();
        for sql in [
            "SELECT id || '|' || user_id || '|' || is_active FROM nutritionist_plans ORDER BY id",
            "SELECT id || '|' || plan_id || '|' || name || '|' || sort_order FROM nutritionist_meal_types ORDER BY id",
            "SELECT id || '|' || meal_type_id || '|' || COALESCE(name, '-') FROM nutritionist_meal_variations ORDER BY id",
            "SELECT id || '|' || variation_id || '|' || quantity FROM nutritionist_meal_items ORDER BY id",
            "SELECT id || '|' || name FROM ingredients ORDER BY id",
        ] {
            let mut read = tx.prepare(sql)?;
            let rows: Vec<String> = read
                .query_map([], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            out += &rows.join("\n");
            out += "\n--\n";
        }
        Ok(out)
    })
}

/// An active template with meals of these names.
fn template(app: &App, user: UserId, names: &[&str]) -> i64 {
    write(app, |tx| {
        let id = templates::create(tx, user, "Mine")?;
        for name in names {
            templates::add_slot(tx, user, id, -1, name)?;
        }
        templates::set_active(tx, user, id)?;
        Ok(id)
    })
}

/// The ids of a plan with a meal, its variation and a food, the plan first.
fn filled(app: &App, user: UserId) -> [i64; 4] {
    write(app, |tx| {
        let sql = "INSERT OR IGNORE INTO ingredients (id, source, name, unit, kcal_per_100, protein_per_100,
                       carbs_per_100, fat_per_100) VALUES (?, 'local', 'Rice', 'g', 350, 7, 78, 1)";
        tx.execute(sql, [RICE])?;
        let plan = nutrition_plans::active(tx, user)?.id;
        let meal = nutrition_plans::add_meal(tx, user, plan, "Lunch")?;
        let variation = nutrition_plans::add_variation(tx, user, plan, meal, None)?;
        let food = FoodId::Ingredient(RICE);
        let item = nutrition_plans::add_item(tx, user, plan, variation, food, 80.0, "g")?;
        Ok([plan, meal, variation, item])
    })
}

fn meals(app: &App, user: UserId) -> Vec<MealType> {
    write(app, |tx| {
        let plan = nutrition_plans::find_active(tx, user)?.unwrap();
        nutrition_plans::load(tx, user, plan.id)
    })
}

fn bob(app: &App) -> UserId {
    write(app, |tx| users::create(tx, "bob@example.com", "x", "Bob"))
}

/// A refused form goes back to the page, which says why, and changes nothing.
async fn refused(browser: &mut Browser<'_>, path: &str, form: &[(&str, &str)], why: &str) {
    let before = state(browser.app);
    let page = browser.post(path, form).await;
    assert_eq!((page.status, &*page.location), (303, PAGE), "{path} {why}");
    assert!(browser.get(PAGE).await.body.contains(&say(why)), "{why}");
    assert_eq!(state(browser.app), before, "{path} {why}");
}

/// Go makes the plan and a meal for each one of the template when the page is read. Here the first new
/// variation does, in the order of the template (DV-219), and with no second meal for a name that differs
/// only in the case of a letter that SQLite does not fold (DV-220).
#[tokio::test]
async fn reading_makes_nothing() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    template(&app, ada, &["Breakfast", "12", "TÈ", "<b>"]);
    let before = state(&app);
    let body = browser.get(PAGE).await.body;
    assert_eq!(body.matches(&say("plan.no_variants")).count(), 4);
    assert!(body.contains("data-new-variation=\"new:12\""));
    assert!(body.contains("data-new-variation=\"new:&#60;b&#62;\""));
    let path = format!("{VARIATIONS}/1/add-food");
    let page = browser.send_with("GET", &path, ("hx-request", "true"), "");
    assert_eq!(page.await.status, 404);
    assert_eq!(state(&app), before);

    for wrong in ["new:Lunch", "new:", "12x", "0", "-1", ""] {
        let form = [("meal_type_id", wrong)];
        let why = "plan.error.meal_type_invalid";
        refused(&mut browser, VARIATIONS, &form, why).await;
    }
    let add = [("meal_type_id", "new:TÈ"), ("name", " Green ")];
    assert_eq!(browser.post(VARIATIONS, &add).await.location, PAGE);
    let made = meals(&app, ada);
    let names: Vec<_> = made
        .iter()
        .map(|m| (&*m.name, m.variations.len()))
        .collect();
    assert_eq!(names, [("Breakfast", 0), ("12", 0), ("TÈ", 1), ("<b>", 0)]);
    assert_eq!(made[2].variations[0].name.as_deref(), Some("Green"));

    // Each button has the meal of its name, whatever the order of the two.
    template(&app, ada, &["<B>", "tè", "12", "BREAKFAST"]);
    let body = browser.get(PAGE).await.body;
    let buttons: Vec<_> = body.split("data-new-variation=\"").skip(1).collect();
    assert_eq!(buttons.len(), 4);
    for (button, (meal, name)) in buttons.iter().zip([
        (&made[3], "&#60;B&#62;"),
        (&made[2], "tè"),
        (&made[1], "12"),
        (&made[0], "BREAKFAST"),
    ]) {
        let says = format!("{}\" data-meal=\"{name}\"", meal.id);
        assert!(button.starts_with(&says), "{says}");
    }

    let again = template(&app, ada, &["tè"]);
    let body = browser.get(PAGE).await.body;
    let key = format!("data-new-variation=\"{}\"", made[2].id);
    assert!(body.contains(&key) && body.contains("Green"), "{again}");
    // Sent again from a page that was open before: one meal.
    browser.post(VARIATIONS, &add[..1]).await;
    let made = meals(&app, ada);
    assert_eq!((made.len(), made[2].variations.len()), (4, 2));
    let gone = [("meal_type_id", "new:12")];
    refused(
        &mut browser,
        VARIATIONS,
        &gone,
        "plan.error.meal_type_invalid",
    )
    .await;
}

/// What is of another is not there, on every route, and stays as it is; no plan is made for who asks.
#[tokio::test]
async fn the_plan_of_another() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let bob = bob(&app);
    let theirs = filled(&app, bob);
    for with_plan in [false, true] {
        if with_plan {
            filled(&app, ada);
        }
        let before = state(&app);
        let mut said = Vec::new();
        for far in [0, 1000] {
            let [_, meal, variation, item] = theirs.map(|id| (id + far).to_string());
            let rice = RICE.to_string();
            let food = [
                ("variation_id", &*variation),
                ("ingredient_id", &rice),
                ("quantity", "50"),
            ];
            let changes: [(String, &[(&str, &str)]); 7] = [
                (VARIATIONS.into(), &[("meal_type_id", &meal), ("name", "X")]),
                (ITEMS.into(), &food),
                (format!("{MEALS}/{meal}/delete"), &[]),
                (format!("{VARIATIONS}/{variation}/delete"), &[]),
                (format!("{VARIATIONS}/{variation}/rename"), &[("name", "X")]),
                (format!("{VARIATIONS}/{variation}/duplicate"), &[]),
                (format!("{ITEMS}/{item}/delete"), &[]),
            ];
            for (path, form) in changes {
                let page = browser.post(&path, form).await;
                assert_eq!(page.status, 404, "{path}");
                said.push(page.body);
            }
            for path in [
                format!("{VARIATIONS}/{variation}/add-food"),
                format!("/nutrizionista/picker?variation_id={variation}"),
            ] {
                let page = browser.send_with("GET", &path, ("hx-request", "true"), "");
                let page = page.await;
                assert_eq!(page.status, 404, "{path}");
                said.push(page.body);
            }
        }
        assert!(said[..9] == said[9..]);
        assert_eq!(state(&app), before);
    }
}

/// The plan of a coach is only read: its ids are not there for the client, whose changes go to their own
/// plan. One that the coach of the link does not have is not followed (DV-221).
#[tokio::test]
async fn the_plan_of_a_coach() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let bob = bob(&app);
    let [plan, meal, variation, item] = filled(&app, bob);
    write(&app, |tx| {
        coach::add_client(tx, bob, ada)?;
        coach::assign_plan(tx, bob, ada, plan)
    });
    let before = state(&app);
    let body = browser.get(PAGE).await.body;
    assert!(body.contains("<strong>Bob</strong>") && body.contains("Rice"));
    assert!(body.contains(&format!("data-var=\"{variation}\"")));
    assert!(!body.contains("/delete\"") && !body.contains("add-food"));
    for path in [
        format!("{MEALS}/{meal}/delete"),
        format!("{VARIATIONS}/{variation}/delete"),
        format!("{VARIATIONS}/{variation}/rename"),
        format!("{VARIATIONS}/{variation}/duplicate"),
        format!("{ITEMS}/{item}/delete"),
    ] {
        assert_eq!(browser.post(&path, &[]).await.status, 404, "{path}");
    }
    assert_eq!(state(&app), before);

    let give = "UPDATE coach_clients SET assigned_plan_id = ? WHERE client_id = ?";
    write(&app, |tx| {
        let cleo = users::create(tx, "cleo@example.com", "x", "Cleo")?;
        let plan = nutrition_plans::active(tx, cleo)?.id;
        Ok(tx.execute(give, [plan, ada.get()])?)
    });
    let body = browser.get(PAGE).await.body;
    assert!(!body.contains("<strong>Bob</strong>") && body.contains("id=\"tpl-menu\""));
}

/// As in Go: a recipe that the coach cannot see any more counts for the client whose it is, and one that
/// the client cannot see with the rights of the coach.
#[tokio::test]
async fn the_recipes_in_the_plan_of_a_coach() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let bob = bob(&app);
    let [plan, meal, _, _] = filled(&app, bob);
    write(&app, |tx| {
        for (owner, grams) in [(ada, 200.0), (bob, 300.0)] {
            let mut values = recipes::Values {
                name: "Soup",
                description: None,
                servings: 1,
                is_public: true,
            };
            let soup = recipes::create(tx, owner, &values)?;
            recipes::add_item(tx, owner, soup, RICE, grams, "g")?;
            let variation = nutrition_plans::add_variation(tx, bob, plan, meal, None)?;
            let food = FoodId::Recipe(soup);
            nutrition_plans::add_item(tx, bob, plan, variation, food, 1.0, "g")?;
            values.is_public = false;
            recipes::update(tx, owner, soup, &values)?;
        }
        coach::add_client(tx, bob, ada)?;
        coach::assign_plan(tx, bob, ada, plan)
    });
    let body = browser.get(PAGE).await.body;
    for kcal in ["700", "1,050"] {
        // The variation and its food.
        let shown = format!("tabular-nums\">{kcal}</span>");
        assert!(body.contains(&shown), "{kcal}");
    }
}

/// In Go the first three are a 500, and there is no limit to a quantity (DV-224).
#[tokio::test]
async fn a_food_that_cannot_be_added() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let [_, _, variation, _] = filled(&app, ada);
    let variation = variation.to_string();
    let rice = RICE.to_string();
    let select = "plan.error.select_item";
    let quantity = "plan.error.quantity";
    for (ingredient, recipe, amount, unit, why) in [
        ("99999999", "", "1", "g", select),
        (&*rice, "1", "1", "g", select),
        (&*rice, "", "1", "kg", quantity),
        (&*rice, "", "100001", "g", quantity),
        (&*rice, "", "NaN", "g", quantity),
        ("", "", "1", "g", select),
    ] {
        let form = [
            ("variation_id", &*variation),
            ("ingredient_id", ingredient),
            ("recipe_id", recipe),
            ("quantity", amount),
            ("qty_unit", unit),
        ];
        refused(&mut browser, ITEMS, &form, why).await;
    }
    let good = [
        ("variation_id", &*variation),
        ("ref_id", &*rice),
        ("quantity", "1,5"),
        ("unit", "pz"),
    ];
    assert_eq!(browser.post(ITEMS, &good).await.location, PAGE);
    let items = &meals(&app, ada)[0].variations[0].items;
    assert_eq!((items[1].quantity, &*items[1].unit), (1.5, "pz"));
}

/// A product is not imported for a variation that is not there; Go keeps it (DV-224).
#[tokio::test]
async fn no_product_stays_of_a_refusal() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let [_, _, variation, _] = filled(&app, ada);
    write(&app, |tx| {
        let sql = "INSERT INTO off_products (barcode, product_name, brands, quantity, kcal_per_100, protein_per_100,
                       carbs_per_100, fat_per_100, has_full_nutrients, updated_at)
                   VALUES ('8000000000017', 'Crackers', '', '', 430, 9, 70, 12, 1, 0)";
        Ok(tx.execute(sql, [])?)
    });
    let before = state(&app);
    for (variation, status) in [(variation + 100, 404), (variation, 303)] {
        let form = [
            ("variation_id", &*variation.to_string()),
            ("barcode", "8000000000017"),
            ("quantity", "30"),
        ];
        assert_eq!(browser.post(ITEMS, &form).await.status, status);
        assert_eq!(state(&app) == before, status == 404);
    }
    let found = write(&app, |tx| ingredients::by_barcode(tx, "8000000000017"));
    assert_eq!(found.food.name, "Crackers");
}

/// DV-223: the names, and how many of each.
#[tokio::test]
async fn a_plan_has_an_end() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let [plan, meal, variation, _] = filled(&app, ada);
    let (long, most) = ("è".repeat(201), "è".repeat(200));
    let meal_id = meal.to_string();
    let one = format!("{VARIATIONS}/{variation}");
    let rename = format!("{one}/rename");
    let name = [("meal_type_id", &*meal_id), ("name", &long)];
    for path in [VARIATIONS, &rename] {
        refused(&mut browser, path, &name, "plan.error.variant_name_long").await;
    }
    refused(&mut browser, MEALS, &name, "plan.error.meal_type_name_long").await;
    browser.post(&rename, &[("name", &most)]).await;
    browser.post(&format!("{one}/duplicate"), &[]).await;
    let copy = meals(&app, ada)[0].variations[1].name.clone().unwrap();
    assert_eq!(copy.chars().count(), 200);
    assert!(copy.ends_with("èè (copy)"));

    write(&app, |tx| {
        for _ in 1..MAX_MEALS {
            nutrition_plans::add_meal(tx, ada, plan, "X")?;
        }
        for _ in 2..MAX_VARIATIONS {
            nutrition_plans::add_variation(tx, ada, plan, meal, None)?;
        }
        for _ in 1..MAX_ITEMS {
            let food = FoodId::Ingredient(RICE);
            nutrition_plans::add_item(tx, ada, plan, variation, food, 1.0, "g")?;
        }
        Ok(())
    });
    // A total past every number.
    let number = ">0 <span class=\"font-normal text-[12.5px] text-muted\">kcal</span>";
    template(&app, ada, &["Lunch"]);
    write(&app, |tx| {
        let sql = "UPDATE ingredients SET kcal_per_100 = 1e308 WHERE id = ?";
        tx.execute(sql, [RICE])?;
        let sql = "UPDATE nutritionist_meal_items SET quantity = 100000 WHERE variation_id = ?";
        Ok(tx.execute(sql, [variation])?)
    });
    let body = browser.get(PAGE).await.body;
    let row = body.split(&format!("data-var=\"{variation}\"")).nth(1);
    let row = row.unwrap().split("data-var=").next().unwrap();
    assert!(row.contains(number), "{row}");

    let meal = [("name", "X"), ("meal_type_id", &*meal_id)];
    let (variation, rice) = (variation.to_string(), RICE.to_string());
    let food = [
        ("variation_id", &*variation),
        ("ingredient_id", &rice),
        ("quantity", "1"),
    ];
    let copy = format!("{one}/duplicate");
    refused(&mut browser, MEALS, &meal, "plan.error.too_many_meals").await;
    for path in [VARIATIONS, &copy] {
        refused(&mut browser, path, &meal, "plan.error.too_many_variants").await;
    }
    refused(&mut browser, ITEMS, &food, "plan.error.too_many_foods").await;
}

/// Copies of a full variation end at the foods of a plan (DV-223).
#[tokio::test]
async fn a_plan_has_an_end_of_foods() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let [plan, meal, full, item] = filled(&app, ada);
    let rice = FoodId::Ingredient(RICE);
    let empty = write(&app, |tx| {
        for _ in 1..MAX_ITEMS {
            nutrition_plans::add_item(tx, ada, plan, full, rice, 1.0, "g")?;
        }
        for _ in 1..MAX_FOODS / MAX_ITEMS {
            nutrition_plans::duplicate_variation(tx, ada, plan, full, None)?;
        }
        nutrition_plans::add_variation(tx, ada, plan, meal, None)
    });
    let why = "plan.error.too_many_plan_foods";
    let copy = format!("{VARIATIONS}/{full}/duplicate");
    let (variation, rice) = (empty.to_string(), RICE.to_string());
    let food = [
        ("variation_id", &*variation),
        ("ingredient_id", &rice),
        ("quantity", "1"),
    ];
    refused(&mut browser, &copy, &[], why).await;
    refused(&mut browser, ITEMS, &food, why).await;
    // With room for one, there is none for a copy.
    browser.post(&format!("{ITEMS}/{item}/delete"), &[]).await;
    refused(&mut browser, &copy, &[], why).await;
    browser.post(ITEMS, &food).await;
    refused(&mut browser, ITEMS, &food, why).await;
}

/// A name that was not read would become that of the main variation (DV-225).
#[tokio::test]
async fn a_form_not_read_whole() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    let [_, meal, variation, _] = filled(&app, ada);
    template(&app, ada, &["Lunch"]);
    // In Go the field of a main variation says "<nil>", which then becomes its name (DV-226).
    let field = "maxlength=\"200\" value=\"\" placeholder=\"Main variant\"";
    assert!(browser.get(PAGE).await.body.contains(field));
    let before = state(&app);
    let token = url_query(&browser.form_token().await);
    let form = format!("csrf_token={token}&meal_type_id={meal}&variation_id={variation}&name=%G1");
    let rename = format!("{VARIATIONS}/{variation}/rename");
    for path in [MEALS, VARIATIONS, &rename, ITEMS] {
        let page = browser.send("POST", path, &form).await;
        assert_eq!(
            (page.status, page.body.trim_end()),
            (400, &*say("week.error.invalid_form")),
            "{path}"
        );
    }
    assert_eq!(state(&app), before);
}

/// A change that waits for the database is not made once the session ended (DV-225).
#[tokio::test]
async fn the_session_ends_meanwhile() {
    // In two sites: an address may sign in only a few times.
    for half in [0..4, 4..8] {
        let (_dir, app, ada) = site(Settings::default());
        let [_, meal, variation, item] = filled(&app, ada);
        let before = state(&app);
        let (meal, variation, rice) = (meal.to_string(), variation.to_string(), RICE.to_string());
        let food = [
            ("variation_id", &*variation),
            ("ingredient_id", &rice),
            ("quantity", "1"),
        ];
        let changes: [(String, &[(&str, &str)]); 8] = [
            (MEALS.into(), &[("name", "X")]),
            (VARIATIONS.into(), &[("meal_type_id", &meal)]),
            (ITEMS.into(), &food),
            (format!("{MEALS}/{meal}/delete"), &[]),
            (format!("{VARIATIONS}/{variation}/delete"), &[]),
            (format!("{VARIATIONS}/{variation}/rename"), &[("name", "X")]),
            (format!("{VARIATIONS}/{variation}/duplicate"), &[]),
            (format!("{ITEMS}/{item}/delete"), &[]),
        ];
        for (path, form) in &changes[half] {
            ends_meanwhile(&app, path, form).await;
        }
        assert_eq!(state(&app), before);
    }
}

/// Go shows a template whose meals it could not read as one without any (DV-225).
#[tokio::test]
async fn what_cannot_be_read_is_an_error() {
    let (_dir, app, ada) = site(Settings::default());
    let mut browser = signed_in(&app).await;
    template(&app, ada, &["Lunch"]);
    assert_eq!(browser.get(PAGE).await.status, 200);
    write(&app, |tx| {
        Ok(tx.execute_batch("DROP TABLE meal_template_slots")?)
    });
    assert_eq!(browser.get(PAGE).await.status, 500);
}
