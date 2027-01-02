//! The templates of a week: the names of its meals.

use std::collections::HashSet;

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use nutreek_domain::text::lower;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::row::{all, exec, first, insert, reorder, time, value};
use crate::{Constraint, Error, Result, What, Write};

/// As many as an account may have (DV-198), and as many meals as a template may (DV-206).
pub const MAX: i64 = 200;
pub const MAX_SLOTS: i64 = 100;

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

/// One of another is not there (DV-205).
pub(crate) fn own(c: &Connection, user: UserId, id: i64) -> Result<()> {
    let sql = "SELECT 1 FROM meal_templates WHERE id = ? AND user_id = ?";
    let row = first(c, sql, [id, user.get()], |_| Ok(()))?;
    row.ok_or(Error::NotFound(What::Template))
}

pub fn create(tx: &Write<'_>, user: UserId, name: &str) -> Result<i64> {
    let sql = "SELECT count(*) FROM meal_templates WHERE user_id = ?";
    if value::<i64>(tx, sql, [user.get()])? >= MAX {
        return Err(Error::TooMany(What::Template));
    }
    let sql = "INSERT INTO meal_templates (user_id, name) VALUES (?, ?)";
    insert(tx, sql, params![user.get(), name.trim()])
}

pub fn rename(tx: &Write<'_>, user: UserId, id: i64, name: &str) -> Result<()> {
    own(tx, user, id)?;
    let sql = "UPDATE meal_templates SET name = ? WHERE id = ?";
    exec(tx, sql, params![name.trim(), id])?;
    Ok(())
}

/// `false` for a template that made a week, which stays (DV-05).
pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<bool> {
    own(tx, user, id)?;
    match exec(tx, "DELETE FROM meal_templates WHERE id = ?", [id]) {
        Err(Error::Constraint(Constraint::ForeignKey, _)) => Ok(false),
        done => done.map(|_| true),
    }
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

/// The names of the meals of the active template, each once in any case and where it comes first;
/// `None` without an active template.
pub fn active_meals(c: &Connection, user: UserId) -> Result<Option<Vec<String>>> {
    let active = list(c, user)?.into_iter().find(|t| t.is_active);
    let Some(active) = active else {
        return Ok(None);
    };
    let mut seen = HashSet::new();
    let names = get(c, user, active.id)?.1.into_iter().map(|slot| slot.name);
    Ok(Some(names.filter(|n| seen.insert(lower(n))).collect()))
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
    let sql = "SELECT count(*) FROM meal_template_slots WHERE template_id = ?";
    if value::<i64>(tx, sql, [id])? >= MAX_SLOTS {
        return Err(Error::TooMany(What::Slot));
    }
    let sql = "INSERT INTO meal_template_slots (template_id, day_of_week, name, sort_order)
               VALUES (?1, ?2, ?3, (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM meal_template_slots
                                    WHERE template_id = ?1 AND day_of_week = ?2))";
    insert(tx, sql, params![id, day, name])
}

pub fn remove_slot(tx: &Write<'_>, user: UserId, id: i64, slot: i64) -> Result<()> {
    own(tx, user, id)?;
    let sql = "DELETE FROM meal_template_slots WHERE id = ? AND template_id = ?";
    found(exec(tx, sql, [slot, id])?, What::Slot)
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
