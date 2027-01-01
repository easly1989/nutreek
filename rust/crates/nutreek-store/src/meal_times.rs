//! The time a user gives to the meals of a name.

use nutreek_domain::date::parse_clock;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, params};

use crate::row::{all, exec, lower, some};
use crate::{Error, Result, Write};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MealTime {
    pub name: String,
    /// "HH:MM".
    pub start: String,
    /// "HH:MM", or empty.
    pub end: String,
}

impl MealTime {
    /// As the app shows it.
    pub fn label(&self) -> String {
        if self.end.is_empty() {
            self.start.clone()
        } else {
            format!("{}–{}", self.start, self.end)
        }
    }
}

/// `start` is "HH:MM"; `end` too and later, or empty.
pub(crate) fn valid_times(start: &str, end: &str) -> Result<()> {
    let clock = |t: &str| t.len() == 5 && parse_clock(t).is_some();
    if clock(start) && (end.is_empty() || clock(end) && end > start) {
        Ok(())
    } else {
        Err(Error::Invalid("time"))
    }
}

/// By time, then by name.
pub fn list(c: &Connection, user: UserId) -> Result<Vec<MealTime>> {
    let sql = "SELECT name, start_time, COALESCE(end_time, '') FROM meal_time_defaults
               WHERE user_id = ? ORDER BY start_time, name";
    all(c, sql, [user.get()], |r| {
        Ok(MealTime {
            name: r.get(0)?,
            start: r.get(1)?,
            end: r.get(2)?,
        })
    })
}

/// The time of a meal name, in any case.
pub fn find<'a>(times: &'a [MealTime], name: &str) -> Option<&'a MealTime> {
    let name = lower(name.trim());
    // The table compares names without the case of the ASCII letters only: of two that differ in the
    // case of another letter, the last counts.
    times.iter().rev().find(|t| lower(&t.name) == name)
}

pub fn set(tx: &Write<'_>, user: UserId, name: &str, start: &str, end: &str) -> Result<()> {
    let name = name.trim();
    if !(1..=200).contains(&name.chars().count()) {
        return Err(Error::Invalid("name"));
    }
    valid_times(start, end)?;
    let sql =
        "INSERT INTO meal_time_defaults (user_id, name, start_time, end_time) VALUES (?, ?, ?, ?)
               ON CONFLICT (user_id, name) DO UPDATE SET name = excluded.name,
                   start_time = excluded.start_time, end_time = excluded.end_time";
    exec(tx, sql, params![user.get(), name, start, some(end)])?;
    Ok(())
}

/// The meals that have the time keep it.
pub fn delete(tx: &Write<'_>, user: UserId, name: &str) -> Result<()> {
    let sql = "DELETE FROM meal_time_defaults WHERE user_id = ? AND name = ?";
    exec(tx, sql, params![user.get(), name.trim()])?;
    Ok(())
}
