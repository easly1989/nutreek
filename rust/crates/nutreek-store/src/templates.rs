//! The templates of a week: the names of its meals.

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::row::{all, exec, first, insert, reorder, time};
use crate::{Error, Result, What, Write};

/// With this many the setup of an account, which can be done again, makes no more (DV-198).
pub const MAX: usize = 200;

#[derive(Clone, Debug)]
pub struct Template {
    pub id: i64,
    pub name: String,
    pub is_active: bool,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub id: i64,
    /// 0 is Monday, -1 every day.
    pub day: i64,
    pub name: String,
}

fn template(r: &Row<'_>) -> rusqlite::Result<Template> {
    Ok(Template {
        id: r.get(0)?,
        name: r.get(1)?,
        is_active: r.get(2)?,
        created_at: time(r, 3)?,
    })
}

pub(crate) fn own(c: &Connection, user: UserId, id: i64) -> Result<()> {
    let sql = "SELECT user_id FROM meal_templates WHERE id = ?";
    match first(c, sql, [id], |r| r.get::<_, i64>(0))? {
        None => Err(Error::NotFound(What::Template)),
        Some(owner) if owner == user.get() => Ok(()),
        Some(_) => Err(Error::Forbidden(What::Template)),
    }
}

pub fn create(tx: &Write<'_>, user: UserId, name: &str) -> Result<i64> {
    let sql = "INSERT INTO meal_templates (user_id, name) VALUES (?, ?)";
    insert(tx, sql, params![user.get(), name.trim()])
}

pub fn rename(tx: &Write<'_>, user: UserId, id: i64, name: &str) -> Result<()> {
    own(tx, user, id)?;
    let sql = "UPDATE meal_templates SET name = ? WHERE id = ?";
    exec(tx, sql, params![name.trim(), id])?;
    Ok(())
}

/// A foreign key refuses a template that made a week, as in Go (OQ-29).
pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    own(tx, user, id)?;
    exec(tx, "DELETE FROM meal_templates WHERE id = ?", [id])?;
    Ok(())
}

/// The active template is one.
pub fn set_active(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    own(tx, user, id)?;
    let sql = "UPDATE meal_templates SET is_active = (id = ?) WHERE user_id = ?";
    exec(tx, sql, [id, user.get()])?;
    Ok(())
}

/// The active one first, then the newest.
pub fn list(c: &Connection, user: UserId) -> Result<Vec<Template>> {
    let sql = "SELECT id, name, is_active, created_at FROM meal_templates
               WHERE user_id = ? ORDER BY is_active DESC, created_at DESC";
    all(c, sql, [user.get()], template)
}

/// A template and its slots, by day and in order.
pub fn get(c: &Connection, user: UserId, id: i64) -> Result<(Template, Vec<Slot>)> {
    own(c, user, id)?;
    let sql = "SELECT id, name, is_active, created_at FROM meal_templates WHERE id = ?";
    let row = first(c, sql, [id], template)?.ok_or(Error::NotFound(What::Template))?;
    let sql = "SELECT id, day_of_week, name FROM meal_template_slots
               WHERE template_id = ? ORDER BY day_of_week, sort_order, id";
    let slots = all(c, sql, [id], |r| {
        Ok(Slot {
            id: r.get(0)?,
            day: r.get(1)?,
            name: r.get(2)?,
        })
    })?;
    Ok((row, slots))
}

fn valid_day(day: i64) -> Result<()> {
    if (-1..=6).contains(&day) {
        Ok(())
    } else {
        Err(Error::Invalid("day"))
    }
}

pub fn add_slot(tx: &Write<'_>, user: UserId, id: i64, day: i64, name: &str) -> Result<i64> {
    own(tx, user, id)?;
    valid_day(day)?;
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("name"));
    }
    let sql = "INSERT INTO meal_template_slots (template_id, day_of_week, name, sort_order)
               VALUES (?1, ?2, ?3, (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM meal_template_slots
                                    WHERE template_id = ?1 AND day_of_week = ?2))";
    insert(tx, sql, params![id, day, name])
}

pub fn remove_slot(tx: &Write<'_>, user: UserId, slot: i64) -> Result<()> {
    let sql = "DELETE FROM meal_template_slots
               WHERE id = ? AND template_id IN (SELECT id FROM meal_templates WHERE user_id = ?)";
    found(exec(tx, sql, [slot, user.get()])?, What::Slot)
}

/// Orders the slots of a day; `ids` holds each of them.
pub fn reorder_slots(tx: &Write<'_>, user: UserId, id: i64, day: i64, ids: &[i64]) -> Result<()> {
    own(tx, user, id)?;
    valid_day(day)?;
    reorder(
        tx,
        "SELECT id FROM meal_template_slots WHERE template_id = ? AND day_of_week = ?",
        [id, day],
        "UPDATE meal_template_slots SET sort_order = ? WHERE id = ? AND template_id = ?",
        ids,
        id,
    )
}
