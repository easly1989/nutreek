//! The weeks of a user: their meals and what is in them.

use std::collections::HashMap;

use jiff::ToSpan;
use jiff::civil::Date;
use nutreek_domain::date::monday_of;
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::{self, Meal, MealItem, RecipeRow};
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::ingredients::{self, food, food_columns};
use crate::meal_times::{self, MealTime, valid_times};
use crate::row::{
    all, day, exec, first, insert, json, lower, number, positive, reorder, some, value,
};
use crate::{Error, FoodId, Result, What, Write, nutrition_plans, recipes, templates};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Week {
    pub id: i64,
    pub monday: Date,
    pub template_id: Option<i64>,
}

/// A meal to add with its items, for the generator of weeks.
#[derive(Clone, Debug)]
pub struct NewMeal {
    /// 0 is Monday.
    pub day: i64,
    pub name: String,
    pub sort_order: i64,
    pub items: Vec<NewItem>,
}

#[derive(Clone, Debug)]
pub struct NewItem {
    pub food: FoodId,
    pub quantity: f64,
    /// "g", "ml" or "pz"; recipes are in servings.
    pub unit: String,
}

/// The place of a row and where it can go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub meal: i64,
    pub day: i64,
    /// The other meals of the day that take food: id, name and start time, or "".
    pub others: Vec<(i64, String, String)>,
}

/// The days a row left and went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moved {
    pub from_day: i64,
    pub to_day: i64,
}

/// An ingredient row of a meal, to replace its ingredient.
#[derive(Clone, Debug, PartialEq)]
pub struct IngredientRow {
    pub id: i64,
    pub ingredient_id: i64,
    pub quantity: f64,
    pub unit: String,
    pub meal_name: String,
    pub day: i64,
}

/// A meal of a day that has a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedMeal {
    pub id: i64,
    pub name: String,
    pub start: String,
    pub note: String,
}

const MEAL: Error = Error::NotFound(What::Meal);
const WEEK: Error = Error::NotFound(What::Plan);
const ITEM: Error = Error::NotFound(What::Item);

fn week(r: &Row<'_>) -> rusqlite::Result<Week> {
    Ok(Week {
        id: r.get(0)?,
        monday: day(r, 1)?,
        template_id: r.get(2)?,
    })
}

/// The week `date` is in, when the user has opened it.
pub fn find(c: &Connection, user: UserId, date: Date) -> Result<Option<Week>> {
    let sql =
        "SELECT id, week_start, template_id FROM weekly_plans WHERE user_id = ? AND week_start = ?";
    let monday = monday_of(date).to_string();
    first(c, sql, params![user.get(), monday], week)
}

/// The week `date` is in, made when it is missing.
pub fn open(tx: &Write<'_>, user: UserId, date: Date) -> Result<Week> {
    let sql = "INSERT OR IGNORE INTO weekly_plans (user_id, week_start) VALUES (?, ?)";
    exec(tx, sql, params![user.get(), monday_of(date).to_string()])?;
    find(tx, user, date)?.ok_or(WEEK)
}

fn own(c: &Connection, user: UserId, id: i64) -> Result<()> {
    let sql = "SELECT 1 FROM weekly_plans WHERE id = ? AND user_id = ?";
    first(c, sql, [id, user.get()], |_| Ok(()))?.ok_or(WEEK)
}

/// Fails unless the meal is the user's; true for a reminder, which holds no food.
fn is_reminder(c: &Connection, user: UserId, meal: i64) -> Result<bool> {
    let sql = "SELECT wp.user_id, m.is_reminder FROM meals m
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE m.id = ?";
    match first(c, sql, [meal], |r| Ok((r.get::<_, i64>(0)?, r.get(1)?)))? {
        None => Err(MEAL),
        Some((owner, reminder)) if owner == user.get() => Ok(reminder),
        Some(_) => Err(WEEK),
    }
}

fn valid_day(day: i64) -> Result<()> {
    if (0..=6).contains(&day) {
        Ok(())
    } else {
        Err(Error::Invalid("day"))
    }
}

/// Records the nutrition plan a week was made from: the user's, or the one their coach gave them.
pub fn set_source(tx: &Write<'_>, user: UserId, id: i64, plan: i64) -> Result<()> {
    nutrition_plans::get(tx, user, plan)?;
    let sql = "UPDATE weekly_plans SET source_plan_id = ? WHERE id = ? AND user_id = ?";
    found(exec(tx, sql, [plan, id, user.get()])?, What::Plan)
}

/// The meals of a week that are not reminders: none means that it can be filled.
pub fn count_meals(c: &Connection, user: UserId, id: i64) -> Result<i64> {
    let sql = "SELECT COUNT(*) FROM meals m JOIN weekly_plans p ON p.id = m.weekly_plan_id
               WHERE p.id = ? AND p.user_id = ? AND m.is_reminder = 0";
    value(c, sql, [id, user.get()])
}

// ---- reading a week --------------------------------------------------------------------------------

/// The meals of a week, by day from Monday. The number of queries does not depend on what is in it.
pub fn load(c: &Connection, user: UserId, id: i64) -> Result<[Vec<Meal>; 7]> {
    let mut days: [Vec<Meal>; 7] = Default::default();
    let sql =
        "SELECT m.day_of_week, m.id, m.name, COALESCE(m.start_time, ''), COALESCE(m.end_time, ''),
                      m.is_reminder, m.note
               FROM meals m JOIN weekly_plans p ON p.id = m.weekly_plan_id
               WHERE p.id = ? AND p.user_id = ?
               ORDER BY m.day_of_week, (m.start_time IS NULL), m.start_time, m.sort_order, m.id";
    let meals: Vec<(usize, Meal)> = all(c, sql, [id, user.get()], |r| {
        Ok((
            usize::from(r.get::<_, u16>(0)?),
            Meal {
                id: r.get(1)?,
                name: r.get(2)?,
                start_time: r.get(3)?,
                end_time: r.get(4)?,
                is_reminder: r.get(5)?,
                note: r.get(6)?,
                items: Vec::new(),
                cheats: Vec::new(),
            },
        ))
    })?;
    if meals.is_empty() {
        return Ok(days);
    }
    let recipes = recipes_of(c, id)?;
    let sql = concat!(
        "SELECT x.meal_id, x.id, x.quantity, x.quantity_unit = 'pz', x.owner_skip, x.recipe_id, ",
        food_columns!(),
        " FROM meal_items x JOIN meals m ON m.id = x.meal_id
          LEFT JOIN ingredients i ON i.id = x.ingredient_id
          WHERE m.weekly_plan_id = ? ORDER BY x.meal_id, x.sort_order, x.id"
    );
    let mut items = items(c, sql, id, &recipes, variations(c, id)?)?;
    // Cheats have no unit: grams or ml of an ingredient, servings of a recipe.
    let sql = concat!(
        "SELECT x.meal_id, x.id, x.quantity, 0, 0, x.recipe_id, ",
        food_columns!(),
        " FROM meal_cheat_items x JOIN meals m ON m.id = x.meal_id
          LEFT JOIN ingredients i ON i.id = x.ingredient_id
          WHERE m.weekly_plan_id = ? ORDER BY x.meal_id, x.sort_order, x.id"
    );
    let mut cheats = self::items(c, sql, id, &recipes, HashMap::new())?;
    for (day, mut meal) in meals {
        meal.items = items.remove(&meal.id).unwrap_or_default();
        meal.cheats = cheats.remove(&meal.id).unwrap_or_default();
        // The CHECK of the table keeps the day from 0 to 6.
        if let Some(day) = days.get_mut(day) {
            day.push(meal);
        }
    }
    Ok(days)
}

/// The recipes a week uses, by id.
fn recipes_of(c: &Connection, week: i64) -> Result<HashMap<i64, nutrition::Recipe>> {
    let sql = "SELECT id, name, servings FROM recipes WHERE id IN (
                   SELECT x.recipe_id FROM meal_items x JOIN meals m ON m.id = x.meal_id WHERE m.weekly_plan_id = ?1
                   UNION
                   SELECT x.recipe_id FROM meal_cheat_items x JOIN meals m ON m.id = x.meal_id WHERE m.weekly_plan_id = ?1)";
    let found = all(c, sql, [week], |r| {
        Ok(nutrition::Recipe {
            id: r.get(0)?,
            name: r.get(1)?,
            servings: r.get(2)?,
            rows: Vec::new(),
        })
    })?;
    let mut recipes: HashMap<_, _> = found.into_iter().map(|r| (r.id, r)).collect();
    let ids: Vec<_> = recipes.keys().copied().collect();
    let sql = concat!(
        "SELECT ri.recipe_id, ri.quantity, ri.quantity_unit = 'pz', ",
        food_columns!(),
        " FROM recipe_ingredients ri JOIN ingredients i ON i.id = ri.ingredient_id
          WHERE ri.recipe_id IN (SELECT value FROM json_each(?)) ORDER BY ri.recipe_id, ri.sort_order, ri.id"
    );
    for (recipe, row) in all(c, sql, [json(&ids)], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            RecipeRow {
                quantity: number(r, 1)?,
                pieces: r.get(2)?,
                ingredient: food(r, 3)?,
            },
        ))
    })? {
        if let Some(recipe) = recipes.get_mut(&recipe) {
            recipe.rows.push(row);
        }
    }
    Ok(recipes)
}

type Variations = HashMap<i64, Vec<(nutrition::Ingredient, f64)>>;

/// The ingredients that replace those of a recipe in its row of the week, by row.
fn variations(c: &Connection, week: i64) -> Result<Variations> {
    let sql = concat!(
        "SELECT v.meal_item_id, v.quantity, ",
        food_columns!(),
        " FROM meal_item_customizations v
          JOIN meal_items x ON x.id = v.meal_item_id
          JOIN meals m ON m.id = x.meal_id
          JOIN ingredients i ON i.id = v.ingredient_id
          WHERE m.weekly_plan_id = ? ORDER BY v.meal_item_id, v.sort_order, v.id"
    );
    let mut out = Variations::new();
    for (item, row) in all(c, sql, [week], |r| {
        Ok((r.get(0)?, (food(r, 2)?, number(r, 1)?)))
    })? {
        out.entry(item).or_default().push(row);
    }
    Ok(out)
}

/// The rows `sql` gives for a week, by meal and in order.
fn items(
    c: &Connection,
    sql: &str,
    week: i64,
    recipes: &HashMap<i64, nutrition::Recipe>,
    mut variations: Variations,
) -> Result<HashMap<i64, Vec<MealItem>>> {
    let mut out: HashMap<i64, Vec<MealItem>> = HashMap::new();
    for (meal, item) in all(c, sql, [week], |r| {
        let id = r.get(1)?;
        let food = match r.get::<_, Option<i64>>(5)? {
            Some(recipe) => match recipes.get(&recipe) {
                Some(recipe) => nutrition::Food::Recipe {
                    recipe: recipe.clone(),
                    customizations: variations.remove(&id),
                },
                None => nutrition::Food::Nothing,
            },
            None => nutrition::Food::Ingredient(food(r, 6)?),
        };
        let item = MealItem {
            id,
            food,
            quantity: number(r, 2)?,
            pieces: r.get(3)?,
            owner_skip: r.get(4)?,
        };
        Ok((r.get(0)?, item))
    })? {
        out.entry(meal).or_default().push(item);
    }
    Ok(out)
}

/// The meals and reminders of a day that have a time, in order.
pub fn timed_meals(c: &Connection, user: UserId, date: Date) -> Result<Vec<TimedMeal>> {
    let sql = "SELECT m.id, m.name, m.start_time, m.note
               FROM meals m JOIN weekly_plans p ON p.id = m.weekly_plan_id
               WHERE p.user_id = ? AND p.week_start = ? AND m.day_of_week = ? AND m.start_time IS NOT NULL
               ORDER BY m.start_time, m.id";
    let day = date.weekday().to_monday_zero_offset();
    let params = params![user.get(), monday_of(date).to_string(), day];
    all(c, sql, params, |r| {
        Ok(TimedMeal {
            id: r.get(0)?,
            name: r.get(1)?,
            start: r.get(2)?,
            note: r.get(3)?,
        })
    })
}

/// The name and the date of a meal.
pub fn meal(c: &Connection, user: UserId, meal: i64) -> Result<(String, Date)> {
    let sql = "SELECT m.name, m.day_of_week, wp.week_start FROM meals m
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE m.id = ? AND wp.user_id = ?";
    let row = first(c, sql, [meal, user.get()], |r| {
        Ok((r.get(0)?, r.get::<_, i64>(1)?, day(r, 2)?))
    })?;
    let (name, day, monday) = row.ok_or(MEAL)?;
    Ok((name, monday.saturating_add(day.days())))
}

// ---- filling a week --------------------------------------------------------------------------------

/// Adds a meal, with the time the user gave its name.
fn insert_meal(
    tx: &Write<'_>,
    week: i64,
    day: i64,
    name: &str,
    sort_order: i64,
    times: &[MealTime],
) -> Result<i64> {
    let time = meal_times::find(times, name);
    let sql =
        "INSERT INTO meals (weekly_plan_id, day_of_week, name, sort_order, start_time, end_time)
               VALUES (?, ?, ?, ?, ?, ?)";
    let start = time.map(|t| &t.start);
    let end = time.and_then(|t| some(&t.end));
    insert(tx, sql, params![week, day, name, sort_order, start, end])
}

/// Adds to a week the meals of a template. The caller checks first that there are none.
pub fn apply_template(tx: &Write<'_>, user: UserId, id: i64, template: i64) -> Result<()> {
    let sql = "SELECT user_id FROM weekly_plans WHERE id = ?";
    let owner: Option<i64> = first(tx, sql, [id], |r| r.get(0))?;
    if owner.ok_or(WEEK)? != user.get() {
        return Err(Error::Forbidden(What::Template));
    }
    templates::own(tx, user, template)?;
    let sql = "UPDATE weekly_plans SET template_id = ? WHERE id = ?";
    exec(tx, sql, [template, id])?;
    let times = meal_times::list(tx, user)?;
    let sql = "SELECT day_of_week, name, sort_order FROM meal_template_slots
               WHERE template_id = ? ORDER BY day_of_week, sort_order";
    let slots: Vec<(i64, String, i64)> = all(tx, sql, [template], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    for (day, name, sort_order) in slots {
        let days = if day == -1 { 0..=6 } else { day..=day };
        for day in days {
            insert_meal(tx, id, day, &name, sort_order, &times)?;
        }
    }
    Ok(())
}

/// Adds the meals of the generator to a week. The caller checks first that there are none.
pub fn add_meals(tx: &Write<'_>, user: UserId, id: i64, meals: &[NewMeal]) -> Result<()> {
    own(tx, user, id)?;
    let times = meal_times::list(tx, user)?;
    for m in meals {
        let meal = insert_meal(tx, id, m.day, &m.name, m.sort_order, &times)?;
        for (i, item) in m.items.iter().enumerate() {
            insert_item(tx, meal, item.food, item.quantity, &item.unit, i as i64)?;
        }
    }
    Ok(())
}

fn insert_item(
    tx: &Write<'_>,
    meal: i64,
    food: FoodId,
    quantity: f64,
    unit: &str,
    sort_order: i64,
) -> Result<i64> {
    let unit = match food {
        FoodId::Recipe(_) => "g",
        FoodId::Ingredient(_) if unit.is_empty() => "g",
        FoodId::Ingredient(_) => unit,
    };
    let sql = "INSERT INTO meal_items (meal_id, recipe_id, ingredient_id, quantity, quantity_unit, sort_order)
               VALUES (?, ?, ?, ?, ?, ?)";
    let (recipe, ingredient) = (food.recipe(), food.ingredient());
    insert(
        tx,
        sql,
        params![meal, recipe, ingredient, quantity, unit, sort_order],
    )
}

/// Fills an empty week with the meals of another: their items, variations and what the people of the
/// household changed. Cheats stay in the week they were eaten in.
pub fn copy(tx: &Write<'_>, user: UserId, from: i64, to: i64) -> Result<()> {
    if from == to {
        return Err(Error::Invalid("week"));
    }
    own(tx, user, from)?;
    own(tx, user, to)?;
    if count_meals(tx, user, to)? > 0 {
        return Err(Error::NotEmpty);
    }
    if count_meals(tx, user, from)? == 0 {
        return Err(Error::Empty);
    }
    let ids = |sql: &str, parent: i64| all(tx, sql, [parent], |r| r.get::<_, i64>(0));
    for meal in ids(
        "SELECT id FROM meals WHERE weekly_plan_id = ? ORDER BY id",
        from,
    )? {
        let sql = "INSERT INTO meals (weekly_plan_id, day_of_week, name, sort_order, start_time, end_time, is_reminder, note)
                   SELECT ?, day_of_week, name, sort_order, start_time, end_time, is_reminder, note
                   FROM meals WHERE id = ?";
        let new_meal = insert(tx, sql, [to, meal])?;
        let sql = "INSERT INTO household_meal_skips (person_id, meal_id)
                   SELECT person_id, ? FROM household_meal_skips WHERE meal_id = ?";
        exec(tx, sql, [new_meal, meal])?;
        let sql = "SELECT id FROM meal_items WHERE meal_id = ? ORDER BY sort_order, id";
        for item in ids(sql, meal)? {
            let sql = "INSERT INTO meal_items (meal_id, recipe_id, ingredient_id, quantity, quantity_unit, sort_order, owner_skip)
                       SELECT ?, recipe_id, ingredient_id, quantity, quantity_unit, sort_order, owner_skip
                       FROM meal_items WHERE id = ?";
            let new_item = insert(tx, sql, [new_meal, item])?;
            let sql = "INSERT INTO meal_item_customizations (meal_item_id, ingredient_id, quantity, sort_order)
                       SELECT ?, ingredient_id, quantity, sort_order FROM meal_item_customizations
                       WHERE meal_item_id = ? ORDER BY sort_order, id";
            exec(tx, sql, [new_item, item])?;
            let sql = "INSERT INTO household_item_quantities (person_id, meal_item_id, quantity)
                       SELECT person_id, ?, quantity FROM household_item_quantities WHERE meal_item_id = ?";
            exec(tx, sql, [new_item, item])?;
        }
    }
    Ok(())
}

/// Deletes every meal of a week.
pub fn clear(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM meals WHERE weekly_plan_id =
               (SELECT id FROM weekly_plans WHERE id = ? AND user_id = ?)";
    exec(tx, sql, [id, user.get()])?;
    Ok(())
}

// ---- meals -----------------------------------------------------------------------------------------

/// Adds a meal at the end of a day. With no start it gets the time the user gave its name, or none.
pub fn add_meal(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    day: i64,
    name: &str,
    start: &str,
    end: &str,
) -> Result<i64> {
    let mut times = Vec::new();
    let name = name.trim();
    if start.is_empty() {
        times = meal_times::list(tx, user)?;
    } else {
        valid_times(start, end)?;
        times.push(MealTime {
            name: name.into(),
            start: start.into(),
            end: end.into(),
        });
    }
    own(tx, user, id)?;
    valid_day(day)?;
    if name.is_empty() {
        return Err(Error::Invalid("name"));
    }
    let sql = "SELECT COALESCE(MAX(sort_order) + 1, 0) FROM meals WHERE weekly_plan_id = ? AND day_of_week = ?";
    let next = value(tx, sql, [id, day])?;
    insert_meal(tx, id, day, name, next, &times)
}

/// Adds a meal without food (a supplement, a medicine) at a time.
#[expect(clippy::too_many_arguments, reason = "the fields of one form")]
pub fn add_reminder(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    day: i64,
    name: &str,
    note: &str,
    start: &str,
    end: &str,
) -> Result<i64> {
    valid_times(start, end)?;
    if note.chars().count() > 200 {
        return Err(Error::Invalid("note"));
    }
    let meal = add_meal(tx, user, id, day, name, start, end)?;
    let sql = "UPDATE meals SET is_reminder = 1, note = ? WHERE id = ?";
    exec(tx, sql, params![note.trim(), meal])?;
    Ok(meal)
}

/// Changes the time of a meal; returns its day.
pub fn set_time(tx: &Write<'_>, user: UserId, meal: i64, start: &str, end: &str) -> Result<i64> {
    valid_times(start, end)?;
    let sql = "UPDATE meals SET start_time = ?, end_time = ?
               WHERE id = ? AND weekly_plan_id IN (SELECT id FROM weekly_plans WHERE user_id = ?)
               RETURNING day_of_week";
    let params = params![start, some(end), meal, user.get()];
    first(tx, sql, params, |r| r.get(0))?.ok_or(MEAL)
}

pub fn remove_meal(tx: &Write<'_>, user: UserId, meal: i64) -> Result<()> {
    let sql = "DELETE FROM meals WHERE id = ?
               AND weekly_plan_id IN (SELECT id FROM weekly_plans WHERE user_id = ?)";
    found(exec(tx, sql, [meal, user.get()])?, What::Meal)
}

/// Orders the meals of a day; `ids` holds each of them.
pub fn reorder_meals(tx: &Write<'_>, user: UserId, id: i64, day: i64, ids: &[i64]) -> Result<()> {
    own(tx, user, id)?;
    valid_day(day)?;
    reorder(
        tx,
        "SELECT id FROM meals WHERE weekly_plan_id = ? AND day_of_week = ?",
        [id, day],
        "UPDATE meals SET sort_order = ? WHERE id = ? AND weekly_plan_id = ?",
        ids,
        id,
    )
}

// ---- items -----------------------------------------------------------------------------------------

/// The user can put `food` in the meal.
fn can_hold(c: &Connection, user: UserId, meal: i64, food: FoodId) -> Result<()> {
    if is_reminder(c, user, meal)? {
        return Err(MEAL);
    }
    match food {
        FoodId::Recipe(id) => recipes::visible(c, user, id),
        FoodId::Ingredient(_) => Ok(()),
    }
}

/// Adds a recipe or an ingredient at the end of a meal.
pub fn add_item(
    tx: &Write<'_>,
    user: UserId,
    meal: i64,
    food: FoodId,
    quantity: f64,
    unit: &str,
) -> Result<i64> {
    can_hold(tx, user, meal, food)?;
    let quantity = positive(quantity)?;
    let unit = match food {
        FoodId::Recipe(_) => "g",
        FoodId::Ingredient(id) => ingredients::stored_unit(tx, unit, id)?,
    };
    let sql = "SELECT COALESCE(MAX(sort_order) + 1, 0) FROM meal_items WHERE meal_id = ?";
    let next = value(tx, sql, [meal])?;
    insert_item(tx, meal, food, quantity, unit, next)
}

pub fn remove_item(tx: &Write<'_>, user: UserId, item: i64) -> Result<()> {
    let sql = "DELETE FROM meal_items WHERE id = ? AND meal_id IN
               (SELECT m.id FROM meals m JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE wp.user_id = ?)";
    found(exec(tx, sql, [item, user.get()])?, What::Item)
}

/// Changes the quantity of a row; the owner eats it from now on. `Customized` for a recipe with
/// variations.
pub fn update_item(
    tx: &Write<'_>,
    user: UserId,
    item: i64,
    quantity: f64,
    unit: &str,
) -> Result<()> {
    let quantity = positive(quantity)?;
    let sql = "SELECT mi.ingredient_id, EXISTS (SELECT 1 FROM meal_item_customizations c WHERE c.meal_item_id = mi.id),
                      mi.quantity_unit
               FROM meal_items mi JOIN meals m ON m.id = mi.meal_id
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE mi.id = ? AND wp.user_id = ?";
    let row = first(tx, sql, [item, user.get()], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    let (ingredient, customized, old_unit): (Option<i64>, bool, String) = row.ok_or(ITEM)?;
    if customized {
        return Err(Error::Customized);
    }
    let unit = match ingredient {
        Some(id) => ingredients::stored_unit(tx, unit, id)?,
        None => "g",
    };
    let sql = "UPDATE meal_items SET quantity = ?, quantity_unit = ?, owner_skip = 0 WHERE id = ?";
    exec(tx, sql, params![quantity, unit, item])?;
    if unit != old_unit {
        forget_quantities(tx, item)?;
    }
    Ok(())
}

/// Forgets what the people of the household set by hand: it was in another unit, or of another food.
pub(crate) fn forget_quantities(tx: &Write<'_>, item: i64) -> Result<()> {
    let sql = "DELETE FROM household_item_quantities WHERE meal_item_id = ?";
    exec(tx, sql, [item])?;
    Ok(())
}

/// The owner does not eat a row, or eats it again. The quantity stays, for the others.
pub fn set_owner_skip(tx: &Write<'_>, user: UserId, item: i64, skip: bool) -> Result<()> {
    let sql = "UPDATE meal_items SET owner_skip = ? WHERE id = ? AND meal_id IN
               (SELECT m.id FROM meals m JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE wp.user_id = ?)";
    found(exec(tx, sql, params![skip, item, user.get()])?, What::Item)
}

/// Orders the rows of a meal; `ids` holds each of them.
pub fn reorder_items(tx: &Write<'_>, user: UserId, meal: i64, ids: &[i64]) -> Result<()> {
    is_reminder(tx, user, meal)?;
    reorder(
        tx,
        "SELECT id FROM meal_items WHERE meal_id = ?",
        [meal],
        "UPDATE meal_items SET sort_order = ? WHERE id = ? AND meal_id = ?",
        ids,
        meal,
    )
}

/// A row that holds an ingredient, not a recipe.
pub fn ingredient_row(c: &Connection, user: UserId, item: i64) -> Result<IngredientRow> {
    let sql = "SELECT mi.id, mi.ingredient_id, mi.quantity, mi.quantity_unit, m.name, m.day_of_week
               FROM meal_items mi JOIN meals m ON m.id = mi.meal_id
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id
               WHERE mi.id = ? AND wp.user_id = ? AND mi.ingredient_id IS NOT NULL";
    let row = first(c, sql, [item, user.get()], |r| {
        Ok(IngredientRow {
            id: r.get(0)?,
            ingredient_id: r.get(1)?,
            quantity: number(r, 2)?,
            unit: r.get(3)?,
            meal_name: r.get(4)?,
            day: r.get(5)?,
        })
    })?;
    row.ok_or(ITEM)
}

/// Puts another ingredient in a row, which keeps its place.
pub fn replace_ingredient(
    tx: &Write<'_>,
    user: UserId,
    item: i64,
    ingredient: i64,
    quantity: f64,
    unit: &str,
) -> Result<()> {
    let quantity = positive(quantity)?;
    ingredient_row(tx, user, item)?;
    ingredients::active(tx, ingredient)?;
    let unit = ingredients::stored_unit(tx, unit, ingredient)?;
    let sql =
        "UPDATE meal_items SET ingredient_id = ?, quantity = ?, quantity_unit = ? WHERE id = ?";
    exec(tx, sql, params![ingredient, quantity, unit, item])?;
    forget_quantities(tx, item)
}

/// Replaces the variations of a recipe row: ingredients and their grams. None takes them away.
pub fn set_variations(tx: &Write<'_>, user: UserId, item: i64, rows: &[(i64, f64)]) -> Result<()> {
    let sql = "SELECT 1 FROM meal_items mi JOIN meals m ON m.id = mi.meal_id
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE mi.id = ? AND wp.user_id = ?";
    first(tx, sql, [item, user.get()], |_| Ok(()))?.ok_or(ITEM)?;
    let sql = "DELETE FROM meal_item_customizations WHERE meal_item_id = ?";
    exec(tx, sql, [item])?;
    if !rows.is_empty() {
        // A row with variations has no quantity to set, so one left out would stay out.
        exec(
            tx,
            "UPDATE meal_items SET owner_skip = 0 WHERE id = ?",
            [item],
        )?;
    }
    let sql =
        "INSERT INTO meal_item_customizations (meal_item_id, ingredient_id, quantity, sort_order)
               VALUES (?, ?, ?, ?)";
    for (i, (ingredient, grams)) in rows.iter().enumerate() {
        exec(
            tx,
            sql,
            params![item, ingredient, positive(*grams)?, i as i64],
        )?;
    }
    Ok(())
}

// ---- moving a row ---------------------------------------------------------------------------------

/// The condition of the meals that take food: no reminder, and no cheats, which would hide the row.
macro_rules! takes_food {
    () => {
        "meals.is_reminder = 0 AND NOT EXISTS (SELECT 1 FROM meal_cheat_items c WHERE c.meal_id = meals.id)"
    };
}

/// The week, the meal and the day of a row, and the name of the meal.
fn place_of(c: &Connection, user: UserId, item: i64) -> Result<(i64, i64, i64, String)> {
    let sql = "SELECT m.weekly_plan_id, m.id, m.day_of_week, m.name
               FROM meal_items mi JOIN meals m ON m.id = mi.meal_id
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE mi.id = ? AND wp.user_id = ?";
    let row = first(c, sql, [item, user.get()], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })?;
    row.ok_or(ITEM)
}

/// The meals of a day that take food: id, name and start time.
fn meals_for_food(c: &Connection, week: i64, day: i64) -> Result<Vec<(i64, String, String)>> {
    let sql = concat!(
        "SELECT id, name, COALESCE(start_time, '') FROM meals WHERE weekly_plan_id = ? AND day_of_week = ? AND ",
        takes_food!(),
        " ORDER BY (start_time IS NULL), start_time, sort_order, id"
    );
    all(c, sql, [week, day], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
}

pub fn place(c: &Connection, user: UserId, item: i64) -> Result<Place> {
    let (week, meal, day, _) = place_of(c, user, item)?;
    let mut others = meals_for_food(c, week, day)?;
    others.retain(|(id, ..)| *id != meal);
    Ok(Place { meal, day, others })
}

/// Moves a row to another meal of the same week: to the end of it, or to its place in `order`, which
/// holds each row of that meal and this one.
pub fn move_item(
    tx: &Write<'_>,
    user: UserId,
    item: i64,
    to: i64,
    order: Option<&[i64]>,
) -> Result<Moved> {
    let (week, _, from_day, _) = place_of(tx, user, item)?;
    let sql = concat!(
        "SELECT day_of_week FROM meals WHERE id = ? AND weekly_plan_id = ? AND ",
        takes_food!()
    );
    let to_day = first(tx, sql, [to, week], |r| r.get(0))?.ok_or(MEAL)?;
    let sql = "UPDATE meal_items SET meal_id = ?1, sort_order =
               (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM meal_items WHERE meal_id = ?1) WHERE id = ?2";
    exec(tx, sql, [to, item])?;
    if let Some(order) = order {
        reorder_items(tx, user, to, order)?;
    }
    Ok(Moved { from_day, to_day })
}

/// Moves a row to another day: to the meal of the same name, else to the last meal, else to a new one.
pub fn move_item_to_day(tx: &Write<'_>, user: UserId, item: i64, day: i64) -> Result<Moved> {
    valid_day(day)?;
    let (week, _, _, name) = place_of(tx, user, item)?;
    let name = name.trim();
    let meals = meals_for_food(tx, week, day)?;
    let same = |(_, other, _): &&(i64, String, String)| lower(other.trim()) == lower(name);
    let to = match meals.iter().find(same).or(meals.last()) {
        Some((id, ..)) => *id,
        None => insert_meal(tx, week, day, name, 0, &meal_times::list(tx, user)?)?,
    };
    move_item(tx, user, item, to, None)
}

// ---- cheats: what was eaten instead ---------------------------------------------------------------

pub fn add_cheat(
    tx: &Write<'_>,
    user: UserId,
    meal: i64,
    food: FoodId,
    quantity: f64,
) -> Result<i64> {
    can_hold(tx, user, meal, food)?;
    let sql = "INSERT INTO meal_cheat_items (meal_id, recipe_id, ingredient_id, quantity, sort_order)
               VALUES (?1, ?2, ?3, ?4,
                       (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM meal_cheat_items WHERE meal_id = ?1))";
    let params = params![meal, food.recipe(), food.ingredient(), positive(quantity)?];
    insert(tx, sql, params)
}

pub fn remove_cheat(tx: &Write<'_>, user: UserId, cheat: i64) -> Result<()> {
    let sql = "DELETE FROM meal_cheat_items WHERE id = ? AND meal_id IN
               (SELECT m.id FROM meals m JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE wp.user_id = ?)";
    found(exec(tx, sql, [cheat, user.get()])?, What::Cheat)
}

/// The day of the week of what was eaten instead of a meal, 0 being Monday.
pub fn cheat_day(c: &Connection, user: UserId, cheat: i64) -> Result<i64> {
    let sql = "SELECT m.day_of_week FROM meal_cheat_items x JOIN meals m ON m.id = x.meal_id
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE x.id = ? AND wp.user_id = ?";
    let row = first(c, sql, [cheat, user.get()], |r| r.get(0))?;
    row.ok_or(Error::NotFound(What::Cheat))
}

/// Whether something was eaten instead of the meal.
pub fn has_cheats(c: &Connection, user: UserId, meal: i64) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM meal_cheat_items x JOIN meals m ON m.id = x.meal_id
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE m.id = ? AND wp.user_id = ?)";
    value(c, sql, [meal, user.get()])
}

/// The meal counts as planned again.
pub fn clear_cheats(tx: &Write<'_>, user: UserId, meal: i64) -> Result<()> {
    let sql = "DELETE FROM meal_cheat_items WHERE meal_id =
               (SELECT m.id FROM meals m JOIN weekly_plans wp ON wp.id = m.weekly_plan_id
                WHERE m.id = ? AND wp.user_id = ?)";
    exec(tx, sql, [meal, user.get()])?;
    Ok(())
}

/// Orders the cheats of a meal; `ids` holds each of them.
pub fn reorder_cheats(tx: &Write<'_>, user: UserId, meal: i64, ids: &[i64]) -> Result<()> {
    is_reminder(tx, user, meal)?;
    reorder(
        tx,
        "SELECT id FROM meal_cheat_items WHERE meal_id = ?",
        [meal],
        "UPDATE meal_cheat_items SET sort_order = ? WHERE id = ? AND meal_id = ?",
        ids,
        meal,
    )
}
