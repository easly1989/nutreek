//! The water drunk.

use std::collections::HashMap;

use jiff::Timestamp;
use jiff::civil::Date;
use nutreek_domain::date::stored_time;
use nutreek_domain::id::UserId;
use rusqlite::{Connection, params};

use crate::error::found;
use crate::row::{all, day, exec, first, value};
use crate::{Error, Result, What, Write};

/// Adds to what was drunk on `date`.
pub fn log(tx: &Write<'_>, user: UserId, date: Date, ml: i64) -> Result<()> {
    if ml <= 0 {
        return Err(Error::Invalid("quantity"));
    }
    let sql = "INSERT INTO water_logs (user_id, logged_at, amount_ml) VALUES (?, ?, ?)";
    exec(tx, sql, params![user.get(), date.to_string(), ml])?;
    Ok(())
}

pub fn total(c: &Connection, user: UserId, date: Date) -> Result<i64> {
    let sql =
        "SELECT COALESCE(SUM(amount_ml), 0) FROM water_logs WHERE user_id = ? AND logged_at = ?";
    value(c, sql, params![user.get(), date.to_string()])
}

/// The totals from `from` to `to`, both included; days without water are absent.
pub fn totals(c: &Connection, user: UserId, from: Date, to: Date) -> Result<HashMap<Date, i64>> {
    let sql = "SELECT logged_at, SUM(amount_ml) FROM water_logs
               WHERE user_id = ? AND logged_at BETWEEN ? AND ? GROUP BY logged_at";
    let params = params![user.get(), from.to_string(), to.to_string()];
    let rows = all(c, sql, params, |r| Ok((day(r, 0)?, r.get(1)?)))?;
    Ok(rows.into_iter().collect())
}

/// The total of a day and when the last of it was logged, for the reminders.
pub fn state(c: &Connection, user: UserId, date: Date) -> Result<(i64, Option<Timestamp>)> {
    let sql = "SELECT COALESCE(SUM(amount_ml), 0), MAX(created_at) FROM water_logs
               WHERE user_id = ? AND logged_at = ?";
    let row = first(c, sql, params![user.get(), date.to_string()], |r| {
        let last: Option<String> = r.get(1)?;
        Ok((r.get(0)?, last.and_then(|t| stored_time(&t))))
    })?;
    Ok(row.unwrap_or_default())
}

/// Takes back the last addition of a day.
pub fn delete_last(tx: &Write<'_>, user: UserId, date: Date) -> Result<()> {
    let sql = "DELETE FROM water_logs WHERE id =
               (SELECT id FROM water_logs WHERE user_id = ? AND logged_at = ? ORDER BY id DESC LIMIT 1)";
    let n = exec(tx, sql, params![user.get(), date.to_string()])?;
    found(n, What::WaterLog)
}
