//! The body weight over time.

use jiff::civil::Date;
use nutreek_domain::body::is_weight;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::row::{all, day, exec, number, value};
use crate::{Error, Result, What, Write};

#[derive(Clone, Debug, PartialEq)]
pub struct WeightLog {
    pub id: i64,
    pub measured_at: Date,
    pub weight_kg: f64,
    pub note: Option<String>,
}

fn weight_log(r: &Row<'_>) -> rusqlite::Result<WeightLog> {
    Ok(WeightLog {
        id: r.get(0)?,
        measured_at: day(r, 1)?,
        weight_kg: number(r, 2)?,
        note: r.get(3)?,
    })
}

/// The longest note of a weigh-in, in characters (DV-196).
pub const MAX_NOTE: usize = 200;

/// A day has one weight: the last one saved.
pub fn log(tx: &Write<'_>, user: UserId, date: Date, kg: f64, note: Option<&str>) -> Result<i64> {
    if !is_weight(kg) {
        return Err(Error::Invalid("weight"));
    }
    if note.is_some_and(|n| n.chars().count() > MAX_NOTE) {
        return Err(Error::Invalid("note"));
    }
    let sql = "INSERT INTO weight_logs (user_id, measured_at, weight_kg, note) VALUES (?, ?, ?, ?)
               ON CONFLICT (user_id, measured_at)
               DO UPDATE SET weight_kg = excluded.weight_kg, note = excluded.note RETURNING id";
    value(tx, sql, params![user.get(), date.to_string(), kg, note])
}

/// The last `limit` weights, the newest first.
pub fn last(c: &Connection, user: UserId, limit: u32) -> Result<Vec<WeightLog>> {
    let sql = "SELECT id, measured_at, weight_kg, note FROM weight_logs
               WHERE user_id = ? ORDER BY measured_at DESC LIMIT ?";
    all(c, sql, params![user.get(), limit], weight_log)
}

/// From `from` to `to`, both included, the oldest first.
pub fn range(c: &Connection, user: UserId, from: Date, to: Date) -> Result<Vec<WeightLog>> {
    let sql = "SELECT id, measured_at, weight_kg, note FROM weight_logs
               WHERE user_id = ? AND measured_at BETWEEN ? AND ? ORDER BY measured_at";
    let params = params![user.get(), from.to_string(), to.to_string()];
    all(c, sql, params, weight_log)
}

pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM weight_logs WHERE id = ? AND user_id = ?";
    found(exec(tx, sql, [id, user.get()])?, What::WeightLog)
}
