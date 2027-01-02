//! No account reads or changes what is of another: every function that takes the id of a user's object
//! is called with the id of someone else's. The same call with the user's own id works, so that a
//! wrong id in this file cannot pass for a refusal.

mod common;

use common::{accounts, dump, food, fresh};
use jiff::Timestamp;
use jiff::civil::date;
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::{Macros, Unit};
use nutreek_store::shopping::{Flag, Have, NewItem, Quantity, RowId, RowKey, Share};
use nutreek_store::*;

/// One of everything of an account.
struct Ids {
    ingredient: i64,
    category: i64,
    activity: i64,
    workout: i64,
    weight: i64,
    person: i64,
    week: i64,
    empty_week: i64,
    meal: i64,
    recipe_row: i64,
    ingredient_row: i64,
    cheat: i64,
    recipe: i64,
    recipe_item: i64,
    template: i64,
    slot: i64,
    plan: i64,
    meal_type: i64,
    variation: i64,
    plan_item: i64,
    reminder: i64,
    list: i64,
    other_list: i64,
    list_item: i64,
    user_item: i64,
    shop: i64,
    token: i64,
    passkey: i64,
    client: UserId,
}

fn fill(tx: &Write<'_>, u: UserId, tag: &str) -> Result<Ids> {
    let day = date(2026, 12, 23);
    let now: Timestamp = "2026-12-23T10:00:00Z".parse().unwrap();
    let last = |sql: &str| Ok::<i64, Error>(tx.query_row(sql, [], |r| r.get(0))?);
    let ingredient = food(tx, u, &format!("Food {tag}"), Some(50.0))?;
    let category = categories::create(tx, u, "Fridge")?;
    categories::assign(tx, u, ingredient, Some(category))?;
    let activity = workout::create_activity(tx, u, "Climbing", 500.0)?;
    let person = household::add(tx, u, "Guest", 1500.0)?;

    let recipe = recipes::create(
        tx,
        u,
        &recipes::Values {
            name: "Soup",
            description: None,
            servings: 2,
            is_public: false,
        },
    )?;
    let recipe_item = recipes::add_item(tx, u, recipe, ingredient, 10.0, "g")?;
    recipes::set_photo(tx, u, recipe, b"photo", b"thumb")?;

    let week = weeks::open(tx, u, day)?.id;
    let empty_week = weeks::open(tx, u, date(2026, 12, 30))?.id;
    let meal = weeks::add_meal(tx, u, week, 2, "Lunch", "12:30", "")?;
    let recipe_row = weeks::add_item(tx, u, meal, FoodId::Recipe(recipe), 1.0, "")?;
    let ingredient_row = weeks::add_item(tx, u, meal, FoodId::Ingredient(ingredient), 80.0, "g")?;
    household::set_quantity(tx, u, person, ingredient_row, 5.0)?;
    let eaten = weeks::add_meal(tx, u, week, 3, "Dinner", "", "")?;
    let cheat = weeks::add_cheat(tx, u, eaten, FoodId::Ingredient(ingredient), 5.0)?;
    let template = templates::create(tx, u, "Usual")?;
    let slot = templates::add_slot(tx, u, template, -1, "Lunch")?;

    let plan = nutrition_plans::create(tx, u, "Plan")?;
    let meal_type = nutrition_plans::add_meal(tx, u, plan, "Lunch")?;
    let variation = nutrition_plans::add_variation(tx, u, plan, meal_type, None)?;
    let food = FoodId::Ingredient(ingredient);
    let plan_item = nutrition_plans::add_item(tx, u, plan, variation, food, 5.0, "g")?;
    let client = users::create(tx, &format!("client-{tag}@x.example"), "h", "Client")?;
    coach::add_client(tx, u, client)?;

    let mut reminder = notifications::reminders(tx, u)?.remove(1);
    reminder.kind = notifications::Kind::Custom;
    (reminder.id, reminder.title) = (0, "Vitamin".into());
    notifications::save(tx, u, &reminder)?;
    let reminder = last("SELECT max(id) FROM reminders")?;
    let url = format!("https://push.example/{tag}");
    notifications::add_device(tx, u, &url, "key", "auth", "")?;

    let list = shopping::open(tx, u, day, None)?.0.id;
    let other_list = shopping::open(tx, u, date(2026, 12, 30), None)?.0.id;
    let item = NewItem {
        ingredient,
        quantity: 100.0,
        by_hand: Default::default(),
        checked: false,
        ignored: false,
    };
    let share = Share {
        ingredient,
        person: 0,
        quantity: 100.0,
    };
    shopping::replace_items(tx, u, list, &[item], &[share])?;
    shopping::add_item(tx, u, list, "Candles", 2.0, "pz")?;
    let merged = common::food(tx, u, &format!("Merged {tag}"), None)?;
    let merge =
        "INSERT INTO shopping_list_merges (shopping_list_id, from_ingredient_id, to_ingredient_id)
                 VALUES (?, ?, ?)";
    tx.execute(merge, [list, merged, ingredient])?;
    let shop = stores::add(tx, u, "Shop", "https://shop.example", "sealed")?;
    stores::save_link(tx, u, ingredient, shop, &product())?;
    api_tokens::create(tx, u, "script", [u.get() as u8; 32])?;
    passkeys::add(
        tx,
        u,
        &passkeys::New {
            user_handle: tag.as_bytes(),
            credential_id: tag.as_bytes(),
            name: "key",
            credential: "{}",
            sign_count: 0,
        },
        now,
    )?;
    Ok(Ids {
        ingredient,
        category,
        activity,
        workout: workout::log(tx, u, activity, day, 30, "", None)?,
        weight: weight::log(tx, u, day, 70.0, None)?,
        person,
        week,
        empty_week,
        meal,
        recipe_row,
        ingredient_row,
        cheat,
        recipe,
        recipe_item,
        template,
        slot,
        plan,
        meal_type,
        variation,
        plan_item,
        reminder,
        list,
        other_list,
        list_item: last("SELECT max(id) FROM shopping_list_items")?,
        user_item: last("SELECT max(id) FROM shopping_user_items")?,
        shop,
        token: last("SELECT max(id) FROM api_tokens")?,
        passkey: last("SELECT max(id) FROM passkeys")?,
        client,
    })
}

fn product() -> stores::Product {
    stores::Product {
        id: "p1".into(),
        name: "Product".into(),
        size_quantity: 500.0,
        size_unit: "g".into(),
        price_cents: Some(189),
        currency: "EUR".into(),
        available: true,
    }
}

/// The user, what the call aims at, and what is the user's own.
type Call<T> = fn(&Write<'_>, UserId, &Ids, &Ids) -> Result<T>;

macro_rules! calls {
    ($($module:ident :: $name:ident => $call:expr;)*) => {
        vec![$((concat!(stringify!($module), "::", stringify!($name)), $call)),*]
    };
}

/// The writes. A name can come more than once: for each id it takes.
fn writes() -> Vec<(&'static str, Call<()>)> {
    fn food(i: &Ids) -> FoodId {
        FoodId::Ingredient(i.ingredient)
    }
    const DAY: jiff::civil::Date = date(2026, 12, 23);
    const FREE: jiff::civil::Date = date(2027, 1, 13);
    fn values() -> ingredients::Values<'static> {
        ingredients::Values {
            name: "X",
            brand: None,
            unit: Unit::Gram,
            per_100: Macros::default(),
            unit_weight_g: Some(50.0),
            default_quantity: None,
            micros: Default::default(),
        }
    }
    /// The undo of a merge that put the ingredient of `t` in its row of the week.
    fn undo(list: i64, t: &Ids) -> shopping_plan::MergeUndo {
        let row = shopping_plan::PlanRow {
            id: t.ingredient_row,
            quantity: 1.0,
            unit: "g".into(),
            merged_unit: "g".into(),
            factor: 1.0,
        };
        shopping_plan::MergeUndo {
            list,
            merged: shopping_plan::Merged::Plan {
                from: t.ingredient + 1,
                to: t.ingredient,
                before: None,
                retargeted: Vec::new(),
                rows: vec![row],
                by_hand: Default::default(),
                to_by_hand: Default::default(),
            },
        }
    }
    calls! {
        api_tokens::revoke => |tx, u, t, _| api_tokens::revoke(tx, u, t.token);
        categories::delete => |tx, u, t, _| categories::delete(tx, u, t.category);
        categories::assign => |tx, u, t, me| categories::assign(tx, u, me.ingredient, Some(t.category));
        coach::remove_client => |tx, u, t, _| coach::remove_client(tx, u, t.client);
        coach::assign_plan => |tx, u, t, me| coach::assign_plan(tx, u, t.client, me.plan);
        coach::assign_plan => |tx, u, t, me| coach::assign_plan(tx, u, me.client, t.plan);
        coach::unassign_plan => |tx, u, t, _| coach::unassign_plan(tx, u, t.client);
        household::update => |tx, u, t, _| household::update(tx, u, t.person, "X", 900.0);
        household::delete => |tx, u, t, _| household::delete(tx, u, t.person);
        household::set_quantity => |tx, u, t, me| household::set_quantity(tx, u, t.person, me.ingredient_row, 1.0);
        household::set_quantity => |tx, u, t, me| household::set_quantity(tx, u, me.person, t.ingredient_row, 1.0);
        household::clear_quantity => |tx, u, t, _| household::clear_quantity(tx, u, t.person, t.ingredient_row);
        household::save_item => |tx, u, t, _| {
            let form = household::ItemForm { owner: Some(7.0), ..Default::default() };
            household::save_item(tx, u, DAY, t.ingredient_row, &form).map(drop)
        };
        household::save_item => |tx, u, t, me| {
            let people = vec![(t.person, household::Eats::Nothing)];
            let form = household::ItemForm { people, ..Default::default() };
            household::save_item(tx, u, DAY, me.ingredient_row, &form).map(drop)
        };
        ingredients::create => |tx, u, t, _| ingredients::create(tx, u, &values(), Some(t.category), &[]).map(drop);
        ingredients::save => |tx, u, t, me| ingredients::save(tx, u, ingredients::Owner::Another, me.ingredient, &values(), Some(t.category), &[]).map(drop);
        ingredients::move_uses => |tx, u, t, _| ingredients::move_uses(tx, u, t.ingredient, t.ingredient + 1).map(drop);
        household::set_skip => |tx, u, t, me| household::set_skip(tx, u, t.person, me.meal, true);
        household::set_skip => |tx, u, t, me| household::set_skip(tx, u, me.person, t.meal, true);
        notifications::save => |tx, u, t, _| {
            let mut r = notifications::reminders(tx, u)?.remove(1);
            (r.kind, r.id, r.title) = (notifications::Kind::Custom, t.reminder, "X".into());
            notifications::save(tx, u, &r)
        };
        notifications::delete => |tx, u, t, _| notifications::delete(tx, u, t.reminder);
        nutrition_plans::set_active => |tx, u, t, _| nutrition_plans::set_active(tx, u, t.plan);
        nutrition_plans::rename => |tx, u, t, _| nutrition_plans::rename(tx, u, t.plan, "X");
        nutrition_plans::delete => |tx, u, t, _| nutrition_plans::delete(tx, u, t.plan);
        nutrition_plans::add_meal => |tx, u, t, _| nutrition_plans::add_meal(tx, u, t.plan, "X").map(drop);
        nutrition_plans::ensure_meals => |tx, u, t, _| nutrition_plans::ensure_meals(tx, u, t.plan, &["X".into()]).map(drop);
        nutrition_plans::delete_meal => |tx, u, t, _| nutrition_plans::delete_meal(tx, u, t.plan, t.meal_type);
        nutrition_plans::delete_meal => |tx, u, t, me| nutrition_plans::delete_meal(tx, u, me.plan, t.meal_type);
        nutrition_plans::add_variation => |tx, u, t, _| nutrition_plans::add_variation(tx, u, t.plan, t.meal_type, None).map(drop);
        nutrition_plans::add_variation => |tx, u, t, me| nutrition_plans::add_variation(tx, u, me.plan, t.meal_type, None).map(drop);
        nutrition_plans::delete_variation => |tx, u, t, _| nutrition_plans::delete_variation(tx, u, t.plan, t.variation);
        nutrition_plans::delete_variation => |tx, u, t, me| nutrition_plans::delete_variation(tx, u, me.plan, t.variation);
        nutrition_plans::rename_variation => |tx, u, t, _| nutrition_plans::rename_variation(tx, u, t.plan, t.variation, Some("X"));
        nutrition_plans::rename_variation => |tx, u, t, me| nutrition_plans::rename_variation(tx, u, me.plan, t.variation, Some("X"));
        nutrition_plans::duplicate_variation => |tx, u, t, _| nutrition_plans::duplicate_variation(tx, u, t.plan, t.variation, None).map(drop);
        nutrition_plans::duplicate_variation => |tx, u, t, me| nutrition_plans::duplicate_variation(tx, u, me.plan, t.variation, None).map(drop);
        nutrition_plans::add_item => |tx, u, t, me| nutrition_plans::add_item(tx, u, t.plan, t.variation, food(me), 1.0, "g").map(drop);
        nutrition_plans::add_item => |tx, u, t, me| nutrition_plans::add_item(tx, u, me.plan, t.variation, food(me), 1.0, "g").map(drop);
        nutrition_plans::add_item => |tx, u, t, me| nutrition_plans::add_item(tx, u, me.plan, me.variation, FoodId::Recipe(t.recipe), 1.0, "g").map(drop);
        nutrition_plans::delete_item => |tx, u, t, _| nutrition_plans::delete_item(tx, u, t.plan, t.plan_item);
        nutrition_plans::delete_item => |tx, u, t, me| nutrition_plans::delete_item(tx, u, me.plan, t.plan_item);
        onboarding::first_week => |tx, u, t, _| onboarding::first_week(tx, u, t.template, FREE);
        planning::apply_template => |tx, u, t, _| planning::apply_template(tx, u, FREE, t.template).map(drop);
        passkeys::touch => |tx, u, t, _| passkeys::touch(tx, u, t.passkey, "{}", 1, Timestamp::UNIX_EPOCH).map(drop);
        passkeys::delete => |tx, u, t, _| passkeys::delete(tx, u, t.passkey);
        recipes::update => |tx, u, t, _| {
            let v = recipes::Values { name: "X", description: None, servings: 1, is_public: true };
            recipes::update(tx, u, t.recipe, &v)
        };
        recipes::delete => |tx, u, t, _| recipes::delete(tx, u, t.recipe);
        recipes::delete_all => |tx, u, t, _| recipes::delete_all(tx, u, &[t.recipe]).map(drop);
        recipes::add_item => |tx, u, t, me| recipes::add_item(tx, u, t.recipe, me.ingredient, 1.0, "g").map(drop);
        recipes::edit => |tx, u, t, me| {
            let (ingredient, quantity, unit) = (me.ingredient, 3.0, "g");
            recipes::edit(tx, u, t.recipe, recipes::Edit::Add { ingredient, quantity, unit })
        };
        recipes::edit => |tx, u, t, me| recipes::edit(tx, u, me.recipe, recipes::Edit::Remove { item: t.recipe_item });
        recipes::update_item => |tx, u, t, _| recipes::update_item(tx, u, t.recipe, t.recipe_item, 1.0, "g");
        recipes::update_item => |tx, u, t, me| recipes::update_item(tx, u, me.recipe, t.recipe_item, 1.0, "g");
        recipes::replace_item => |tx, u, t, me| recipes::replace_item(tx, u, t.recipe, t.recipe_item, me.ingredient, 1.0, "g");
        recipes::replace_item => |tx, u, t, me| recipes::replace_item(tx, u, me.recipe, t.recipe_item, me.ingredient, 1.0, "g");
        recipes::remove_item => |tx, u, t, _| recipes::remove_item(tx, u, t.recipe_item);
        recipes::duplicate => |tx, u, t, _| recipes::duplicate(tx, u, t.recipe, "X").map(drop);
        recipes::confirm_draft => |tx, u, t, _| {
            tx.execute("UPDATE recipes SET is_draft = 1 WHERE id = ? AND user_id = ?", [t.recipe, u.get()])?;
            recipes::confirm_draft(tx, u, t.recipe)
        };
        recipes::set_photo => |tx, u, t, _| recipes::set_photo(tx, u, t.recipe, b"x", b"y");
        recipes::delete_photo => |tx, u, t, _| recipes::delete_photo(tx, u, t.recipe);
        shopping::replace_items => |tx, u, t, _| shopping::replace_items(tx, u, t.list, &[], &[]);
        shopping::set_quantity => |tx, u, t, _| shopping::set_quantity(tx, u, t.list_item, 1.0, "g");
        shopping::set_quantity => |tx, u, t, _| shopping::set_quantity(tx, u, t.list_item, 1.0, "pz");
        shopping::check => |tx, u, t, _| shopping::check(tx, u, RowId::Item(t.list_item), Flag::Set(true));
        shopping::check => |tx, u, t, _| shopping::check(tx, u, RowId::UserItem(t.user_item), Flag::Toggle);
        shopping::ignore => |tx, u, t, _| shopping::ignore(tx, u, RowId::Item(t.list_item), Flag::Toggle);
        shopping::ignore => |tx, u, t, _| shopping::ignore(tx, u, RowId::UserItem(t.user_item), Flag::Set(true));
        shopping::save_order => |tx, u, t, _| shopping::save_order(tx, u, t.list, &[RowKey::UserItem(t.user_item)]);
        shopping::save_order => |tx, u, t, me| shopping::save_order(tx, u, me.other_list, &[RowKey::UserItem(t.user_item)]);
        shopping::keep_apart => |tx, u, t, _| shopping::keep_apart(tx, u, t.list, RowKey::Ingredient(1), RowKey::Ingredient(2));
        shopping::apply_at_home => |tx, u, t, _| shopping::apply_at_home(tx, u, t.list, &[(RowKey::UserItem(t.user_item), Have::All)]);
        shopping::apply_at_home => |tx, u, t, me| shopping::apply_at_home(tx, u, me.list, &[(RowKey::UserItem(t.user_item), Have::All)]);
        shopping::add_text_item => |tx, u, t, _| shopping::add_text_item(tx, u, t.list, "X", "").map(drop);
        shopping::add_item => |tx, u, t, _| shopping::add_item(tx, u, t.list, "X", 1.0, "g").map(drop);
        shopping::update_item => |tx, u, t, _| shopping::update_item(tx, u, t.user_item, "X", Quantity::Text("some"));
        shopping::remove_item => |tx, u, t, _| shopping::remove_item(tx, u, t.user_item);
        shopping::reorder_items => |tx, u, t, _| shopping::reorder_items(tx, u, t.list, &[t.user_item]);
        shopping::copy_items => |tx, u, t, me| shopping::copy_items(tx, u, t.other_list, &[me.user_item]).map(drop);
        shopping::copy_items => |tx, u, t, me| shopping::copy_items(tx, u, me.other_list, &[t.user_item]).map(drop);
        shopping_plan::generate => |tx, u, t, _| shopping_plan::generate(tx, u, t.other_list);
        shopping_plan::merge => |tx, u, t, _| {
            let (keep, drop) = (RowKey::Ingredient(t.ingredient), RowKey::UserItem(t.user_item));
            shopping_plan::merge(tx, u, t.list, keep, drop).map(std::mem::drop)
        };
        shopping_plan::merge => |tx, u, t, me| {
            let (keep, drop) = (RowKey::Ingredient(me.ingredient), RowKey::UserItem(t.user_item));
            shopping_plan::merge(tx, u, me.list, keep, drop).map(std::mem::drop)
        };
        shopping_plan::undo_merge => |tx, u, t, _| shopping_plan::undo_merge(tx, u, t.list, &undo(t.list, t));
        stores::update => |tx, u, t, _| stores::update(tx, u, t.shop, "X", "https://x.example", None);
        stores::set_enabled => |tx, u, t, _| stores::set_enabled(tx, u, t.shop, false);
        stores::delete => |tx, u, t, _| stores::delete(tx, u, t.shop);
        stores::save_link => |tx, u, t, me| stores::save_link(tx, u, me.ingredient, t.shop, &product());
        stores::set_price => |tx, u, t, _| stores::set_price(tx, u, t.shop, "p1", None, false);
        templates::rename => |tx, u, t, _| templates::rename(tx, u, t.template, "X");
        templates::delete => |tx, u, t, _| templates::delete(tx, u, t.template).map(drop);
        templates::set_active => |tx, u, t, _| templates::set_active(tx, u, t.template);
        templates::add_slot => |tx, u, t, _| templates::add_slot(tx, u, t.template, 0, "X").map(drop);
        templates::remove_slot => |tx, u, t, _| templates::remove_slot(tx, u, t.template, t.slot);
        templates::reorder_slots => |tx, u, t, _| templates::reorder_slots(tx, u, t.template, -1, &[t.slot]);
        weeks::set_source => |tx, u, t, me| weeks::set_source(tx, u, t.week, me.plan);
        weeks::set_source => |tx, u, t, me| weeks::set_source(tx, u, me.week, t.plan);
        weeks::apply_template => |tx, u, t, me| weeks::apply_template(tx, u, t.week, me.template);
        weeks::apply_template => |tx, u, t, me| weeks::apply_template(tx, u, me.week, t.template);
        weeks::add_meals => |tx, u, t, _| weeks::add_meals(tx, u, t.week, &[]);
        weeks::copy => |tx, u, t, me| weeks::copy(tx, u, t.week, me.empty_week);
        weeks::copy => |tx, u, t, me| weeks::copy(tx, u, me.week, t.empty_week);
        weeks::clear => |tx, u, t, _| weeks::clear(tx, u, t.week);
        weeks::add_meal => |tx, u, t, _| weeks::add_meal(tx, u, t.week, 0, "X", "", "").map(drop);
        weeks::add_reminder => |tx, u, t, _| weeks::add_reminder(tx, u, t.week, 0, "X", "", "08:00", "").map(drop);
        weeks::set_time => |tx, u, t, _| weeks::set_time(tx, u, t.meal, "08:00", "").map(drop);
        weeks::remove_meal => |tx, u, t, _| weeks::remove_meal(tx, u, t.meal);
        weeks::reorder_meals => |tx, u, t, _| weeks::reorder_meals(tx, u, t.week, 2, &[t.meal]);
        weeks::add_item => |tx, u, t, me| weeks::add_item(tx, u, t.meal, food(me), 1.0, "g").map(drop);
        weeks::add_item => |tx, u, t, me| weeks::add_item(tx, u, me.meal, FoodId::Recipe(t.recipe), 1.0, "g").map(drop);
        weeks::remove_item => |tx, u, t, _| weeks::remove_item(tx, u, t.ingredient_row);
        weeks::update_item => |tx, u, t, _| weeks::update_item(tx, u, t.ingredient_row, 1.0, "g");
        weeks::set_owner_skip => |tx, u, t, _| weeks::set_owner_skip(tx, u, t.ingredient_row, true);
        weeks::reorder_items => |tx, u, t, _| weeks::reorder_items(tx, u, t.meal, &[t.ingredient_row, t.recipe_row]);
        weeks::replace_ingredient => |tx, u, t, me| weeks::replace_ingredient(tx, u, t.ingredient_row, me.ingredient, 1.0, "g");
        weeks::set_variations => |tx, u, t, me| weeks::set_variations(tx, u, t.recipe_row, &[(me.ingredient, 1.0)]);
        weeks::move_item => |tx, u, t, me| weeks::move_item(tx, u, t.recipe_row, me.meal, None).map(drop);
        weeks::move_item => |tx, u, t, me| weeks::move_item(tx, u, me.recipe_row, t.meal, None).map(drop);
        weeks::move_item_to_day => |tx, u, t, _| weeks::move_item_to_day(tx, u, t.recipe_row, 5).map(drop);
        weeks::add_cheat => |tx, u, t, me| weeks::add_cheat(tx, u, t.meal, food(me), 1.0).map(drop);
        weeks::add_cheat => |tx, u, t, me| weeks::add_cheat(tx, u, me.meal, FoodId::Recipe(t.recipe), 1.0).map(drop);
        weeks::remove_cheat => |tx, u, t, _| weeks::remove_cheat(tx, u, t.cheat);
        weeks::clear_cheats => |tx, u, t, _| weeks::clear_cheats(tx, u, t.meal + 1);
        weeks::reorder_cheats => |tx, u, t, _| weeks::reorder_cheats(tx, u, t.meal + 1, &[t.cheat]);
        weight::delete => |tx, u, t, _| weight::delete(tx, u, t.weight);
        workout::log => |tx, u, t, _| workout::log(tx, u, t.activity, DAY, 10, "", None).map(drop);
        workout::update => |tx, u, t, me| workout::update(tx, u, t.workout, me.activity, 10, "");
        workout::update => |tx, u, t, me| workout::update(tx, u, me.workout, t.activity, 10, "");
        workout::delete => |tx, u, t, _| workout::delete(tx, u, t.workout);
    }
}

/// The reads: whether they show something.
fn reads() -> Vec<(&'static str, Call<bool>)> {
    calls! {
        categories::of_ingredients => |c, u, t, _| Ok(!categories::of_ingredients(c, u, &[t.ingredient])?.is_empty());
        categories::ingredients_in => |c, u, t, _| Ok(!categories::ingredients_in(c, u, t.category)?.is_empty());
        categories::same_category => |c, u, t, _| Ok(!categories::same_category(c, u, t.ingredient)?.is_empty());
        household::changes => |c, u, t, _| Ok(!household::changes(c, u, t.week)?.quantities.is_empty());
        household::item => |c, u, t, _| household::item(c, u, date(2026, 12, 23), t.ingredient_row).map(|_| true);
        household::units => |c, u, t, _| Ok(!household::units(c, u, t.week)?.is_empty());
        // By the name of the category the user gave it.
        ingredients::search_in => |c, u, t, _| Ok(!ingredients::search_in(c, u, "fridge", 5, Some(&[t.ingredient]))?.is_empty());
        ingredients::uses_in_weeks => |c, u, t, _| Ok(!ingredients::uses_in_weeks(c, u, &[t.ingredient])?.is_empty());
        nutrition_plans::get => |c, u, t, _| nutrition_plans::get(c, u, t.plan).map(|_| true);
        nutrition_plans::load => |c, u, t, _| nutrition_plans::load(c, u, t.plan).map(|_| true);
        nutrition_plans::names => |c, u, t, _| nutrition_plans::names(c, u, t.plan, t.variation).map(|_| true);
        recipes::get => |c, u, t, _| recipes::get(c, u, t.recipe).map(|_| true);
        recipes::own => |c, u, t, _| recipes::own(c, u, t.recipe).map(|()| true);
        recipes::holds => |c, u, t, _| {
            c.execute("INSERT INTO meal_cheat_items (meal_id, recipe_id, quantity) VALUES (?, ?, 1)", [t.meal, t.recipe])?;
            Ok(!recipes::holds(c, u, &[t.recipe])?.is_empty())
        };
        recipes::photo => |c, u, t, _| recipes::photo(c, u, t.recipe, false).map(|_| true);
        recipes::photo_etag => |c, u, t, _| Ok(recipes::photo_etag(c, u, t.recipe)?.is_some());
        shopping::get => |c, u, t, _| shopping::get(c, u, t.list).map(|_| true);
        shopping::load => |c, u, t, _| shopping::load(c, u, t.list).map(|_| true);
        shopping::shares => |c, u, t, _| Ok(!shopping::shares(c, u, t.list)?.is_empty());
        shopping::usage => |c, u, t, _| Ok(!shopping::usage(c, u, &[t.ingredient])?.is_empty());
        shopping::merges => |c, u, t, _| Ok(!shopping::merges(c, u, t.list)?.is_empty());
        stores::get => |c, u, t, _| stores::get(c, u, t.shop).map(|_| true);
        stores::linked_ingredient => |c, u, t, _| Ok(stores::linked_ingredient(c, u, t.shop, "p1")?.is_some());
        stores::links => |c, u, t, _| Ok(!stores::links(c, u, &[t.ingredient])?.is_empty());
        stores::links_of_plugin => |c, u, t, _| Ok(!stores::links_of_plugin(c, u, t.shop)?.is_empty());
        templates::get => |c, u, t, _| templates::get(c, u, t.template).map(|_| true);
        weeks::count_meals => |c, u, t, _| Ok(weeks::count_meals(c, u, t.week)? > 0);
        weeks::load => |c, u, t, _| Ok(weeks::load(c, u, t.week)?.iter().any(|d| !d.is_empty()));
        weeks::meal => |c, u, t, _| weeks::meal(c, u, t.meal).map(|_| true);
        weeks::cheat_day => |c, u, t, _| weeks::cheat_day(c, u, t.cheat).map(|_| true);
        weeks::has_cheats => |c, u, t, _| weeks::has_cheats(c, u, t.meal + 1);
        weeks::ingredient_row => |c, u, t, _| weeks::ingredient_row(c, u, t.ingredient_row).map(|_| true);
        weeks::place => |c, u, t, _| weeks::place(c, u, t.ingredient_row).map(|_| true);
        workout::get => |c, u, t, _| workout::get(c, u, t.workout).map(|_| true);
    }
}

#[test]
fn no_account_reaches_into_another() {
    let (_dir, db) = fresh();
    let (alice, bob) = accounts(&db);
    let (hers, his) = db
        .write_blocking(|tx| Ok((fill(tx, alice, "alice")?, fill(tx, bob, "bob")?)))
        .unwrap();
    let undo = |f: &mut dyn FnMut(&Write<'_>)| {
        let out = db.write_blocking(|tx| {
            f(tx);
            Err::<(), _>(Error::Invalid("undone"))
        });
        assert!(matches!(out, Err(Error::Invalid("undone"))));
    };
    for (name, call) in writes() {
        undo(&mut |tx| {
            let own = call(tx, alice, &hers, &hers);
            assert!(own.is_ok(), "{name} on the user's own: {own:?}");
        });
        undo(&mut |tx| {
            let before = dump(tx);
            if call(tx, bob, &hers, &his).is_ok() {
                assert!(before == dump(tx), "{name} changed what is of another");
            }
        });
    }
    for (name, call) in reads() {
        undo(&mut |tx| {
            let own = call(tx, alice, &hers, &hers);
            assert!(matches!(own, Ok(true)), "{name} on the user's own: {own:?}");
        });
        undo(&mut |tx| {
            assert!(
                !matches!(call(tx, bob, &hers, &his), Ok(true)),
                "{name} shows what is of another"
            );
        });
    }
}

/// Every public function that takes a user and an id is in the lists above.
#[test]
fn the_lists_are_complete() {
    let listed: Vec<_> = writes()
        .iter()
        .map(|w| w.0)
        .chain(reads().iter().map(|r| r.0))
        .collect();
    // `step` counts time and `quantity` things, not rows.
    let ids = [
        ": i64,",
        ": i64)",
        "&[i64]",
        "&[(i64",
        "RowId",
        "RowKey",
        "FoodId",
        "coach: UserId, client",
    ];
    let not_ids = [
        "activities",
        "create_activity",
        "enable_totp",
        "use_step",
        "log",
        "update_profile",
        "same_content",
        "name_exists",
        "add_client",
        "reorder",
        "open",
    ];
    let mut missing = Vec::new();
    for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
        let path = file.unwrap().path();
        let module = path.file_stem().unwrap().to_str().unwrap().to_owned();
        let source = std::fs::read_to_string(&path).unwrap();
        for f in source.split("\npub fn ").skip(1) {
            let (name, rest) = f.split_once(['(', '<']).unwrap();
            let args = rest.split("->").next().unwrap();
            let args = args.split_whitespace().collect::<Vec<_>>().join(" ");
            let full = format!("{module}::{name}");
            if args.contains("UserId")
                && ids.iter().any(|i| args.contains(i))
                && !not_ids.contains(&name)
                && !listed.contains(&full.as_str())
            {
                missing.push(full);
            }
        }
    }
    assert_eq!(missing, Vec::<String>::new());
}
