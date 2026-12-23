//! The people who share the week of an account.

use std::collections::{HashMap, HashSet};

use nutreek_domain::id::UserId;
use rusqlite::{Connection, params};

use crate::error::found;
use crate::row::{all, exec, first, insert, number, value};
use crate::{Error, Result, What, Write};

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
