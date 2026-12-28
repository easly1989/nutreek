//! The people who share the week of an account.

use std::collections::{HashMap, HashSet};

use jiff::civil::Date;
use nutreek_domain::date::monday_of;
use nutreek_domain::household::{self as rules, OwnerChange, by_hand, owner_change, ratio};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::MealItem;
use rusqlite::{Connection, params};

use crate::error::found;
use crate::row::{all, exec, first, insert, number, value};
use crate::{Error, Result, What, Write, users, weeks};

/// Besides the owner of the account.
pub const MAX_PEOPLE: i64 = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: i64,
    pub name: String,
    pub target_kcal: f64,
}

/// What each person changed in a week, by person.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// Meal row -> quantity set by hand.
    pub quantities: HashMap<i64, HashMap<i64, f64>>,
    /// Meals not eaten.
    pub skipped: HashMap<i64, HashSet<i64>>,
}

pub fn list(c: &Connection, user: UserId) -> Result<Vec<Person>> {
    let sql = "SELECT id, name, target_kcal FROM household_people WHERE user_id = ? ORDER BY sort_order, id";
    all(c, sql, [user.get()], |r| {
        Ok(Person {
            id: r.get(0)?,
            name: r.get(1)?,
            target_kcal: number(r, 2)?,
        })
    })
}

fn valid(name: &str, kcal: f64) -> Result<&str> {
    let name = name.trim();
    if (1..=60).contains(&name.chars().count()) && (500.0..=6000.0).contains(&kcal) {
        Ok(name)
    } else {
        Err(Error::Invalid("person"))
    }
}

pub fn add(tx: &Write<'_>, user: UserId, name: &str, kcal: f64) -> Result<i64> {
    let name = valid(name, kcal)?;
    let sql = "SELECT COUNT(*) FROM household_people WHERE user_id = ?";
    let have: i64 = value(tx, sql, [user.get()])?;
    if have >= MAX_PEOPLE {
        return Err(Error::Invalid("person"));
    }
    let sql =
        "INSERT INTO household_people (user_id, name, target_kcal, sort_order) VALUES (?, ?, ?, ?)";
    insert(tx, sql, params![user.get(), name, kcal, have])
}

pub fn update(tx: &Write<'_>, user: UserId, id: i64, name: &str, kcal: f64) -> Result<()> {
    let name = valid(name, kcal)?;
    let sql = "UPDATE household_people SET name = ?, target_kcal = ? WHERE id = ? AND user_id = ?";
    found(
        exec(tx, sql, params![name, kcal, id, user.get()])?,
        What::Person,
    )
}

/// Removes a person with all they changed. The shopping lists too: the next person can get the id.
pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM household_people WHERE id = ? AND user_id = ?";
    found(exec(tx, sql, [id, user.get()])?, What::Person)?;
    let sql = "DELETE FROM shopping_list_shares WHERE person_id = ?
               AND shopping_list_id IN (SELECT id FROM shopping_lists WHERE user_id = ?)";
    exec(tx, sql, [id, user.get()])?;
    Ok(())
}

pub fn changes(c: &Connection, user: UserId, plan: i64) -> Result<Changes> {
    let mut out = Changes::default();
    let rows = all(
        c,
        "SELECT q.person_id, q.meal_item_id, q.quantity
         FROM household_item_quantities q
         JOIN household_people p ON p.id = q.person_id
         JOIN meal_items i ON i.id = q.meal_item_id
         JOIN meals m ON m.id = i.meal_id
         WHERE p.user_id = ? AND m.weekly_plan_id = ?",
        [user.get(), plan],
        |r| Ok((r.get(0)?, r.get(1)?, number(r, 2)?)),
    )?;
    for (person, item, quantity) in rows {
        let person = out.quantities.entry(person).or_default();
        person.insert(item, quantity);
    }
    let rows = all(
        c,
        "SELECT s.person_id, s.meal_id
         FROM household_meal_skips s
         JOIN household_people p ON p.id = s.person_id
         JOIN meals m ON m.id = s.meal_id
         WHERE p.user_id = ? AND m.weekly_plan_id = ?",
        [user.get(), plan],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    for (person, meal) in rows {
        out.skipped.entry(person).or_default().insert(meal);
    }
    Ok(out)
}

/// The unit each row of a week is kept in: "g", "ml" or "pz".
pub fn units(c: &Connection, user: UserId, plan: i64) -> Result<HashMap<i64, String>> {
    let sql = "SELECT i.id, i.quantity_unit FROM meal_items i
               JOIN meals m ON m.id = i.meal_id
               JOIN weekly_plans w ON w.id = m.weekly_plan_id
               WHERE w.id = ? AND w.user_id = ?";
    let rows = all(c, sql, [plan, user.get()], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.into_iter().collect())
}

/// Both the person and the row of the week must be the user's.
fn owns_item(c: &Connection, user: UserId, person: i64, item: i64) -> Result<()> {
    let sql = "SELECT 1 FROM household_people p, meal_items i
               JOIN meals m ON m.id = i.meal_id
               JOIN weekly_plans w ON w.id = m.weekly_plan_id
               WHERE p.id = ?1 AND p.user_id = ?3 AND i.id = ?2 AND w.user_id = ?3";
    first(c, sql, [person, item, user.get()], |_| Ok(()))?.ok_or(Error::NotFound(What::Person))
}

fn owns_meal(c: &Connection, user: UserId, person: i64, meal: i64) -> Result<()> {
    let sql = "SELECT 1 FROM household_people p, meals m
               JOIN weekly_plans w ON w.id = m.weekly_plan_id
               WHERE p.id = ?1 AND p.user_id = ?3 AND m.id = ?2 AND w.user_id = ?3";
    first(c, sql, [person, meal, user.get()], |_| Ok(()))?.ok_or(Error::NotFound(What::Person))
}

/// Sets by hand what a person eats of a row, 0 for nothing.
pub fn set_quantity(
    tx: &Write<'_>,
    user: UserId,
    person: i64,
    item: i64,
    quantity: f64,
) -> Result<()> {
    if !(0.0..=100_000.0).contains(&quantity) {
        return Err(Error::Invalid("quantity"));
    }
    owns_item(tx, user, person, item)?;
    let sql =
        "INSERT INTO household_item_quantities (person_id, meal_item_id, quantity) VALUES (?, ?, ?)
               ON CONFLICT (person_id, meal_item_id) DO UPDATE SET quantity = excluded.quantity";
    exec(tx, sql, params![person, item, quantity])?;
    Ok(())
}

/// Goes back to the quantity worked out from the person's target.
pub fn clear_quantity(tx: &Write<'_>, user: UserId, person: i64, item: i64) -> Result<()> {
    owns_item(tx, user, person, item)?;
    let sql = "DELETE FROM household_item_quantities WHERE person_id = ? AND meal_item_id = ?";
    exec(tx, sql, [person, item])?;
    Ok(())
}

/// The row of a week changed unit: what was set by hand is `factor` times as much in the new one.
pub(crate) fn convert_quantities(tx: &Write<'_>, item: i64, factor: f64) -> Result<()> {
    let sql = "UPDATE household_item_quantities SET quantity = quantity * ? WHERE meal_item_id = ?";
    exec(tx, sql, params![factor, item])?;
    Ok(())
}

pub fn set_skip(tx: &Write<'_>, user: UserId, person: i64, meal: i64, skip: bool) -> Result<()> {
    owns_meal(tx, user, person, meal)?;
    let sql = if skip {
        "INSERT OR IGNORE INTO household_meal_skips (person_id, meal_id) VALUES (?, ?)"
    } else {
        "DELETE FROM household_meal_skips WHERE person_id = ? AND meal_id = ?"
    };
    exec(tx, sql, [person, meal])?;
    Ok(())
}

// ---- what everybody eats of a row ------------------------------------------------------------------

/// A row of a week, for the dialog that says who eats how much of it.
#[derive(Clone, Debug)]
pub struct ItemRow {
    pub item: MealItem,
    /// "g", "ml" or "pz"; "g" for a recipe, which is in servings.
    pub unit: String,
    /// 0 is Monday.
    pub day: i64,
    /// Nobody in a meal with cheats: it is already eaten.
    pub people: Vec<ItemPerson>,
}

#[derive(Clone, Debug)]
pub struct ItemPerson {
    pub person: Person,
    /// The quantity worked out from the person's target.
    pub auto: f64,
    /// What they eat: that, what was set by hand, or 0 when they skip the meal.
    pub quantity: f64,
    /// What was set by hand, which stays while they skip the meal.
    pub by_hand: Option<f64>,
}

/// What the form says a person eats of a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eats {
    /// The quantity worked out from the target.
    Auto,
    Quantity(f64),
    Nothing,
}

/// The form of the dialog, and of a row just added.
#[derive(Clone, Debug, Default)]
pub struct ItemForm<'a> {
    /// The quantity typed for the owner; `None` leaves it as it is.
    pub owner: Option<f64>,
    /// The owner does not eat it: the quantity stays, for the others.
    pub skip_owner: bool,
    /// The unit of `owner`; `None` is that of the row.
    pub unit: Option<&'a str>,
    /// By person. Those not named stay as they are.
    pub people: Vec<(i64, Eats)>,
}

/// A row of the week of `date`.
pub fn item(c: &Connection, user: UserId, date: Date, item: i64) -> Result<ItemRow> {
    let not_found = || Error::NotFound(What::Item);
    let sql = "SELECT wp.id, m.day_of_week, mi.quantity_unit FROM meal_items mi
               JOIN meals m ON m.id = mi.meal_id
               JOIN weekly_plans wp ON wp.id = m.weekly_plan_id
               WHERE mi.id = ? AND wp.user_id = ? AND wp.week_start = ?";
    let params = params![item, user.get(), monday_of(date).to_string()];
    let row = first(c, sql, params, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let (week, day, unit) = row.ok_or_else(not_found)?;
    let days = weeks::load(c, user, week)?;
    let mut rows = days.iter().flatten().flat_map(|m| {
        let items = m.items.iter();
        items.map(move |i| (m, i))
    });
    let (meal, item) = rows.find(|(_, i)| i.id == item).ok_or_else(not_found)?;
    let mut people = Vec::new();
    if meal.cheats.is_empty() {
        let owner = users::get(c, user)?.profile.targets.kcal.unwrap_or(0.0);
        let mut changes = changes(c, user, week)?;
        for person in list(c, user)? {
            let rule = rules::Person {
                ratio: ratio(person.target_kcal, owner),
                quantities: changes.quantities.remove(&person.id).unwrap_or_default(),
                skipped: changes.skipped.remove(&person.id).unwrap_or_default(),
            };
            people.push(ItemPerson {
                auto: rule.auto(item),
                quantity: rule.quantity(meal.id, item),
                by_hand: rule.quantities.get(&item.id).copied(),
                person,
            });
        }
    }
    Ok(ItemRow {
        item: item.clone(),
        unit,
        day,
        people,
    })
}

fn valid_quantity(quantity: f64) -> Result<f64> {
    if (0.0..=100_000.0).contains(&quantity) {
        Ok(quantity)
    } else {
        Err(Error::Invalid("quantity"))
    }
}

/// Saves who eats how much of a row of the week of `date`; returns its day. A wrong number saves
/// nothing.
pub fn save_item(
    tx: &Write<'_>,
    user: UserId,
    date: Date,
    id: i64,
    form: &ItemForm<'_>,
) -> Result<i64> {
    let mut row = item(tx, user, date, id)?;
    let mut new_unit = false;
    // The variations of a recipe say how much it is.
    if !row.item.is_customized() && (form.owner.is_some() || form.skip_owner) {
        let typed = form.owner.map(valid_quantity).transpose()?;
        let unit = form.unit.unwrap_or(&row.unit);
        if !matches!(unit, "g" | "ml" | "pz") {
            return Err(Error::Invalid("unit"));
        }
        match owner_change(&row.item, typed, form.skip_owner, unit != row.unit) {
            OwnerChange::Nothing => {}
            OwnerChange::Skip => weeks::set_owner_skip(tx, user, id, true)?,
            OwnerChange::Save { quantity, skip } => {
                weeks::update_item(tx, user, id, quantity, unit)?;
                if skip {
                    weeks::set_owner_skip(tx, user, id, true)?;
                }
                new_unit = unit != row.unit;
            }
        }
        // What the others get by their target follows the owner's quantity.
        row = item(tx, user, date, id)?;
    }
    for p in &row.people {
        let person = p.person.id;
        let Some((_, eats)) = form.people.iter().find(|(id, _)| *id == person) else {
            continue;
        };
        let by_hand = match *eats {
            Eats::Nothing => Some(0.0),
            Eats::Auto => None,
            Eats::Quantity(typed) => by_hand(valid_quantity(typed)?, p.auto),
        };
        match by_hand {
            // What was typed is in the old unit.
            _ if new_unit && *eats != Eats::Nothing => {}
            Some(quantity) => set_quantity(tx, user, person, id, quantity)?,
            None => clear_quantity(tx, user, person, id)?,
        }
    }
    Ok(row.day)
}
