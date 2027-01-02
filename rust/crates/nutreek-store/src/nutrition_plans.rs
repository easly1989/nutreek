//! The nutrition plans: a library for each user, one of them active. A coach can give one of theirs to
//! a client.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use nutreek_domain::id::UserId;
use nutreek_domain::nutrition;
use nutreek_domain::text::lower;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::ingredients::{food, food_columns};
use crate::row::{all, exec, first, insert, json, number, positive, value};
use crate::{Error, FoodId, Result, What, Write, recipes};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub id: i64,
    pub user_id: i64,
    pub name: String,
    pub notes: Option<String>,
    pub is_active: bool,
}

#[derive(Clone, Debug)]
pub struct MealType {
    pub id: i64,
    pub name: String,
    pub variations: Vec<Variation>,
}

#[derive(Clone, Debug)]
pub struct Variation {
    pub id: i64,
    /// `None` is the main variation.
    pub name: Option<String>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    pub food: Food,
    /// Servings of a recipe; an amount in `unit` of an ingredient.
    pub quantity: f64,
    /// "g", "ml" or "pz".
    pub unit: String,
}

#[derive(Clone, Debug)]
pub enum Food {
    Recipe {
        id: i64,
        name: String,
        servings: i64,
    },
    Ingredient {
        food: nutrition::Ingredient,
        brand: Option<String>,
    },
}

const PLAN: Error = Error::NotFound(What::Plan);

/// As many meals, variations and foods as a plan may have, and as many foods as a variation may (DV-223).
pub const MAX_MEALS: i64 = 500;
pub const MAX_VARIATIONS: i64 = 500;
pub const MAX_FOODS: i64 = 2000;
pub const MAX_ITEMS: i64 = 100;

fn plan(r: &Row<'_>) -> rusqlite::Result<Plan> {
    Ok(Plan {
        id: r.get(0)?,
        user_id: r.get(1)?,
        name: r.get(2)?,
        notes: r.get(3)?,
        is_active: r.get(4)?,
    })
}

/// The active plan of the user, who may have none yet: reading makes none (DV-09).
pub fn find_active(c: &Connection, user: UserId) -> Result<Option<Plan>> {
    let sql = "SELECT id, user_id, name, notes, is_active FROM nutritionist_plans
               WHERE user_id = ? AND is_active = 1";
    first(c, sql, [user.get()], plan)
}

/// The same, made when there is none.
pub fn active(tx: &Write<'_>, user: UserId) -> Result<Plan> {
    if let Some(plan) = find_active(tx, user)? {
        return Ok(plan);
    }
    let make = "INSERT INTO nutritionist_plans (user_id, is_active) VALUES (?, 1)";
    exec(tx, make, [user.get()])?;
    find_active(tx, user)?.ok_or(PLAN)
}

/// Adds a plan to the library, not active.
pub fn create(tx: &Write<'_>, user: UserId, name: &str) -> Result<i64> {
    let sql = "INSERT INTO nutritionist_plans (user_id, name, is_active) VALUES (?, ?, 0)";
    insert(tx, sql, params![user.get(), name])
}

/// The active plan first, then the oldest.
pub fn list(c: &Connection, user: UserId) -> Result<Vec<Plan>> {
    let sql = "SELECT id, user_id, name, notes, is_active FROM nutritionist_plans
               WHERE user_id = ? ORDER BY is_active DESC, created_at, id";
    all(c, sql, [user.get()], plan)
}

/// The id of the plan that the coach of the user `?1` gave them, which must be one of that coach
/// (DV-221); NULL without one.
macro_rules! assigned {
    () => {
        "(SELECT cc.assigned_plan_id FROM coach_clients cc
          JOIN nutritionist_plans given ON given.id = cc.assigned_plan_id AND given.user_id = cc.coach_id
          WHERE cc.client_id = ?1)"
    };
}

/// A plan of the user, or the one their coach gave them.
pub fn get(c: &Connection, user: UserId, id: i64) -> Result<Plan> {
    let sql = concat!(
        "SELECT id, user_id, name, notes, is_active FROM nutritionist_plans
         WHERE id = ?2 AND (user_id = ?1 OR id = ",
        assigned!(),
        ")"
    );
    first(c, sql, [user.get(), id], plan)?.ok_or(PLAN)
}

pub fn set_active(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    own(tx, user, id)?;
    // In two steps: the index lets one plan be active at any moment.
    let sql = "UPDATE nutritionist_plans SET is_active = 0 WHERE user_id = ?";
    exec(tx, sql, [user.get()])?;
    let sql =
        "UPDATE nutritionist_plans SET is_active = 1, updated_at = CURRENT_TIMESTAMP WHERE id = ?";
    exec(tx, sql, [id])?;
    Ok(())
}

pub fn rename(tx: &Write<'_>, user: UserId, id: i64, name: &str) -> Result<()> {
    let sql = "UPDATE nutritionist_plans SET name = ?, updated_at = CURRENT_TIMESTAMP WHERE id = ? AND user_id = ?";
    found(exec(tx, sql, params![name, id, user.get()])?, What::Plan)
}

/// The active plan is not deleted.
pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM nutritionist_plans WHERE id = ? AND user_id = ? AND is_active = 0";
    found(exec(tx, sql, [id, user.get()])?, What::Plan)
}

/// The meals of a plan that [`get`] gives, with their variations and items. Three queries, for a plan
/// of any size.
pub fn load(c: &Connection, user: UserId, id: i64) -> Result<Vec<MealType>> {
    get(c, user, id)?;
    let sql = concat!(
        "SELECT ni.variation_id, ni.id, ni.quantity, ni.quantity_unit, r.id, r.name, r.servings, i.brand, ",
        food_columns!(),
        " FROM nutritionist_meal_items ni
          JOIN nutritionist_meal_variations v ON v.id = ni.variation_id
          JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
          LEFT JOIN recipes r ON r.id = ni.recipe_id
          LEFT JOIN ingredients i ON i.id = ni.ingredient_id
          WHERE t.plan_id = ? ORDER BY ni.variation_id, ni.sort_order, ni.id"
    );
    let mut items: HashMap<i64, Vec<Item>> = HashMap::new();
    for (variation, item) in all(c, sql, [id], |r| {
        let food = match r.get(4)? {
            Some(id) => Food::Recipe {
                id,
                name: r.get(5)?,
                servings: r.get(6)?,
            },
            None => Food::Ingredient {
                food: food(r, 8)?,
                brand: r.get(7)?,
            },
        };
        Ok((
            r.get(0)?,
            Item {
                id: r.get(1)?,
                food,
                quantity: number(r, 2)?,
                unit: r.get(3)?,
            },
        ))
    })? {
        items.entry(variation).or_default().push(item);
    }
    let sql = "SELECT v.meal_type_id, v.id, v.name FROM nutritionist_meal_variations v
               JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
               WHERE t.plan_id = ? ORDER BY v.sort_order, v.id";
    let mut variations: HashMap<i64, Vec<Variation>> = HashMap::new();
    for (meal, id, name) in all(c, sql, [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
        variations.entry(meal).or_default().push(Variation {
            id,
            name,
            items: items.remove(&id).unwrap_or_default(),
        });
    }
    let sql =
        "SELECT id, name FROM nutritionist_meal_types WHERE plan_id = ? ORDER BY sort_order, id";
    let meals = all(c, sql, [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(meals
        .into_iter()
        .map(|(id, name)| MealType {
            id,
            name,
            variations: variations.remove(&id).unwrap_or_default(),
        })
        .collect())
}

/// The plan `np` that the weeks of the user `?1` are drawn from: the one their coach gave them, else
/// their active one.
macro_rules! effective {
    () => {
        concat!(
            "(np.id = ",
            assigned!(),
            " OR (np.user_id = ?1 AND np.is_active = 1 AND ",
            assigned!(),
            " IS NULL))"
        )
    };
}

/// That plan; `None` when the user has none yet: reading makes none (DV-09).
pub fn effective(c: &Connection, user: UserId) -> Result<Option<Plan>> {
    let sql = concat!(
        "SELECT np.id, np.user_id, np.name, np.notes, np.is_active FROM nutritionist_plans np WHERE ",
        effective!()
    );
    first(c, sql, [user.get()], plan)
}

/// Whether that plan has at least one item: a week can be made from it.
pub fn has_items(c: &Connection, user: UserId) -> Result<bool> {
    let sql = concat!(
        "SELECT EXISTS (SELECT 1 FROM nutritionist_meal_items ni
         JOIN nutritionist_meal_variations v ON v.id = ni.variation_id
         JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
         JOIN nutritionist_plans np ON np.id = t.plan_id WHERE ",
        effective!(),
        ")"
    );
    value(c, sql, [user.get()])
}

/// The ingredients that plan has for a meal of this name, in any case, and their brands.
pub fn suggested(
    c: &Connection,
    user: UserId,
    meal: &str,
) -> Result<Vec<(nutrition::Ingredient, Option<String>)>> {
    // SQLite folds the case of ASCII letters only (DV-220).
    let sql = concat!(
        "SELECT t.id, t.name FROM nutritionist_meal_types t
         JOIN nutritionist_plans np ON np.id = t.plan_id WHERE ",
        effective!()
    );
    let meals = all(c, sql, [user.get()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let wanted = lower(meal);
    let meals = meals
        .into_iter()
        .filter(|(_, name): &(i64, String)| lower(name) == wanted);
    let meals: Vec<_> = meals.map(|(id, _)| id).collect();
    let sql = concat!(
        "SELECT DISTINCT ",
        food_columns!(),
        ", i.brand FROM nutritionist_meal_items ni
         JOIN nutritionist_meal_variations v ON v.id = ni.variation_id
         JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
         JOIN nutritionist_plans np ON np.id = t.plan_id
         JOIN ingredients i ON i.id = ni.ingredient_id
         WHERE ",
        effective!(),
        " AND t.id IN (SELECT value FROM json_each(?2))"
    );
    all(c, sql, params![user.get(), json(&meals)], |r| {
        Ok((food(r, 0)?, r.get(8)?))
    })
}

fn own(c: &Connection, user: UserId, id: i64) -> Result<()> {
    let sql = "SELECT 1 FROM nutritionist_plans WHERE id = ? AND user_id = ?";
    first(c, sql, [id, user.get()], |_| Ok(()))?.ok_or(PLAN)
}

/// The meal of a variation in a plan of the user.
fn meal_of(c: &Connection, user: UserId, plan: i64, variation: i64) -> Result<i64> {
    let sql = "SELECT v.meal_type_id FROM nutritionist_meal_variations v
               JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
               JOIN nutritionist_plans np ON np.id = t.plan_id
               WHERE v.id = ? AND np.id = ? AND np.user_id = ?";
    let meal = first(c, sql, [variation, plan, user.get()], |r| r.get(0))?;
    meal.ok_or(Error::NotFound(What::Variation))
}

/// The names of a variation in a plan of the user: that of its meal and its own.
pub fn names(
    c: &Connection,
    user: UserId,
    plan: i64,
    variation: i64,
) -> Result<(String, Option<String>)> {
    meal_of(c, user, plan, variation)?;
    let sql = "SELECT t.name, v.name FROM nutritionist_meal_variations v
               JOIN nutritionist_meal_types t ON t.id = v.meal_type_id WHERE v.id = ?";
    let names = first(c, sql, [variation], |r| Ok((r.get(0)?, r.get(1)?)))?;
    names.ok_or(Error::NotFound(What::Variation))
}

/// Fails when the count that `sql` makes for `id` is `max` already.
fn room(tx: &Write<'_>, sql: &str, id: i64, max: i64, what: What) -> Result<()> {
    if value::<i64>(tx, sql, [id])? >= max {
        return Err(Error::TooMany(what));
    }
    Ok(())
}

/// Fails with `TooMany(What::Plan)` when the plan has no room for `more` foods.
fn room_for_foods(tx: &Write<'_>, plan: i64, more: i64) -> Result<()> {
    let sql = "SELECT count(*) FROM nutritionist_meal_items i
               JOIN nutritionist_meal_variations v ON v.id = i.variation_id
               JOIN nutritionist_meal_types t ON t.id = v.meal_type_id WHERE t.plan_id = ?";
    room(tx, sql, plan, MAX_FOODS + 1 - more, What::Plan)
}

/// Adds a meal at the end of a plan.
pub fn add_meal(tx: &Write<'_>, user: UserId, plan: i64, name: &str) -> Result<i64> {
    own(tx, user, plan)?;
    let sql = "SELECT count(*) FROM nutritionist_meal_types WHERE plan_id = ?";
    room(tx, sql, plan, MAX_MEALS, What::MealType)?;
    let sql = "INSERT INTO nutritionist_meal_types (plan_id, name, sort_order) VALUES (?1, ?2,
               (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM nutritionist_meal_types WHERE plan_id = ?1))";
    insert(tx, sql, params![plan, name])
}

/// Adds those of `names` that are no meal of the plan yet, in any case and in their order. The ids of
/// the meals by their name in lower case: of two with the same name the last.
pub fn ensure_meals(
    tx: &Write<'_>,
    user: UserId,
    plan: i64,
    names: &[String],
) -> Result<HashMap<String, i64>> {
    own(tx, user, plan)?;
    let sql =
        "SELECT name, id FROM nutritionist_meal_types WHERE plan_id = ? ORDER BY sort_order, id";
    let have = all(tx, sql, [plan], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?;
    let have = have.into_iter().map(|(name, id)| (lower(&name), id));
    let mut meals: HashMap<_, _> = have.collect();
    for name in names {
        if let Entry::Vacant(missing) = meals.entry(lower(name)) {
            missing.insert(add_meal(tx, user, plan, name)?);
        }
    }
    Ok(meals)
}

pub fn delete_meal(tx: &Write<'_>, user: UserId, plan: i64, meal: i64) -> Result<()> {
    own(tx, user, plan)?;
    let sql = "DELETE FROM nutritionist_meal_types WHERE id = ? AND plan_id = ?";
    found(exec(tx, sql, [meal, plan])?, What::MealType)
}

fn insert_variation(tx: &Write<'_>, meal: i64, name: Option<&str>) -> Result<i64> {
    let sql = "SELECT count(*) FROM nutritionist_meal_variations v
               JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
               WHERE t.plan_id = (SELECT plan_id FROM nutritionist_meal_types WHERE id = ?)";
    room(tx, sql, meal, MAX_VARIATIONS, What::Variation)?;
    let sql = "INSERT INTO nutritionist_meal_variations (meal_type_id, name, sort_order) VALUES (?1, ?2,
               (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM nutritionist_meal_variations WHERE meal_type_id = ?1))";
    insert(tx, sql, params![meal, name])
}

/// Adds a variation at the end of a meal.
pub fn add_variation(
    tx: &Write<'_>,
    user: UserId,
    plan: i64,
    meal: i64,
    name: Option<&str>,
) -> Result<i64> {
    own(tx, user, plan)?;
    let sql = "SELECT 1 FROM nutritionist_meal_types WHERE id = ? AND plan_id = ?";
    let meal_found = first(tx, sql, [meal, plan], |_| Ok(()))?;
    meal_found.ok_or(Error::NotFound(What::MealType))?;
    insert_variation(tx, meal, name)
}

pub fn delete_variation(tx: &Write<'_>, user: UserId, plan: i64, variation: i64) -> Result<()> {
    meal_of(tx, user, plan, variation)?;
    let sql = "DELETE FROM nutritionist_meal_variations WHERE id = ?";
    exec(tx, sql, [variation])?;
    Ok(())
}

/// `None` makes it the main variation again.
pub fn rename_variation(
    tx: &Write<'_>,
    user: UserId,
    plan: i64,
    variation: i64,
    name: Option<&str>,
) -> Result<()> {
    meal_of(tx, user, plan, variation)?;
    let sql = "UPDATE nutritionist_meal_variations SET name = ? WHERE id = ?";
    exec(tx, sql, params![name, variation])?;
    Ok(())
}

/// Copies a variation with its items at the end of the same meal.
pub fn duplicate_variation(
    tx: &Write<'_>,
    user: UserId,
    plan: i64,
    variation: i64,
    name: Option<&str>,
) -> Result<i64> {
    let meal = meal_of(tx, user, plan, variation)?;
    let sql = "SELECT count(*) FROM nutritionist_meal_items WHERE variation_id = ?";
    room_for_foods(tx, plan, value(tx, sql, [variation])?)?;
    let copy = insert_variation(tx, meal, name)?;
    let sql = "INSERT INTO nutritionist_meal_items (variation_id, recipe_id, ingredient_id, quantity, quantity_unit, sort_order)
               SELECT ?, recipe_id, ingredient_id, quantity, quantity_unit, sort_order
               FROM nutritionist_meal_items WHERE variation_id = ?";
    exec(tx, sql, [copy, variation])?;
    Ok(copy)
}

/// Adds a recipe or an ingredient at the end of a variation. `unit` is kept as given.
pub fn add_item(
    tx: &Write<'_>,
    user: UserId,
    plan: i64,
    variation: i64,
    food: FoodId,
    quantity: f64,
    unit: &str,
) -> Result<i64> {
    meal_of(tx, user, plan, variation)?;
    if let FoodId::Recipe(id) = food {
        recipes::visible(tx, user, id)?;
    }
    let sql = "SELECT count(*) FROM nutritionist_meal_items WHERE variation_id = ?";
    room(tx, sql, variation, MAX_ITEMS, What::Item)?;
    room_for_foods(tx, plan, 1)?;
    let sql = "INSERT INTO nutritionist_meal_items (variation_id, recipe_id, ingredient_id, quantity, quantity_unit, sort_order)
               VALUES (?1, ?2, ?3, ?4, ?5,
                       (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM nutritionist_meal_items WHERE variation_id = ?1))";
    let params = params![
        variation,
        food.recipe(),
        food.ingredient(),
        positive(quantity)?,
        unit
    ];
    insert(tx, sql, params)
}

pub fn delete_item(tx: &Write<'_>, user: UserId, plan: i64, item: i64) -> Result<()> {
    let sql = "DELETE FROM nutritionist_meal_items WHERE id = ? AND variation_id IN
               (SELECT v.id FROM nutritionist_meal_variations v
                JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
                JOIN nutritionist_plans np ON np.id = t.plan_id WHERE np.id = ? AND np.user_id = ?)";
    found(exec(tx, sql, [item, plan, user.get()])?, What::Item)
}
