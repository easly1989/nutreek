//! The workouts and their activities.

use jiff::civil::Date;
use nutreek_domain::id::UserId;
use nutreek_domain::text::required;
use nutreek_domain::workout::workout_kcal;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::row::{all, day, exec, first, insert, number, opt_number, some};
use crate::{Error, Result, What, Write};

#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    pub id: i64,
    /// The key of a built-in activity's translation; empty for the user's own.
    pub code: String,
    pub name: String,
    pub kcal_per_hour: f64,
    pub sort_order: i64,
    pub is_custom: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkoutLog {
    pub id: i64,
    pub activity_id: i64,
    pub code: String,
    pub name: String,
    pub date: Date,
    pub minutes: i64,
    pub kcal: f64,
    pub note: Option<String>,
    /// "HH:MM", or empty.
    pub at_time: String,
}

/// An activity and a duration logged lately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub activity_id: i64,
    pub code: String,
    pub name: String,
    pub minutes: i64,
}

/// The built-in activities, then the user's own.
pub fn activities(c: &Connection, user: UserId) -> Result<Vec<Activity>> {
    let sql = "SELECT id, COALESCE(code, ''), name, kcal_per_hour, sort_order, user_id IS NOT NULL
               FROM workout_activities WHERE user_id IS NULL OR user_id = ?
               ORDER BY user_id IS NOT NULL, sort_order, name";
    all(c, sql, [user.get()], |r| {
        Ok(Activity {
            id: r.get(0)?,
            code: r.get(1)?,
            name: r.get(2)?,
            kcal_per_hour: number(r, 3)?,
            sort_order: r.get(4)?,
            is_custom: r.get(5)?,
        })
    })
}

pub fn create_activity(
    tx: &Write<'_>,
    user: UserId,
    name: &str,
    kcal_per_hour: f64,
) -> Result<i64> {
    let name = required(name, 60).ok_or(Error::Invalid("activity"))?;
    if !(1.0..=2000.0).contains(&kcal_per_hour) {
        return Err(Error::Invalid("activity"));
    }
    let sql = "INSERT INTO workout_activities (name, kcal_per_hour, sort_order, user_id) VALUES (?, ?, 0, ?)";
    insert(tx, sql, params![name, kcal_per_hour, user.get()]).map_err(|e| e.taken(What::Activity))
}

/// The kcal of `minutes` of an activity the user can log, for the weight in the profile.
fn kcal(c: &Connection, user: UserId, activity: i64, minutes: i64) -> Result<f64> {
    if !(1..=720).contains(&minutes) {
        return Err(Error::Invalid("duration"));
    }
    let sql = "SELECT wa.kcal_per_hour, u.weight_kg FROM workout_activities wa, users u
               WHERE wa.id = ? AND u.id = ? AND (wa.user_id IS NULL OR wa.user_id = u.id)";
    let row = first(c, sql, [activity, user.get()], |r| {
        Ok((number(r, 0)?, opt_number(r, 1)?))
    })?;
    let (per_hour, weight) = row.ok_or(Error::NotFound(What::Activity))?;
    Ok(workout_kcal(per_hour, minutes, weight.unwrap_or(0.0)))
}

/// `at_time` is "HH:MM" or empty.
pub fn log(
    tx: &Write<'_>,
    user: UserId,
    activity: i64,
    date: Date,
    minutes: i64,
    at_time: &str,
    note: Option<&str>,
) -> Result<i64> {
    if note.is_some_and(|n| n.chars().count() > 200) {
        return Err(Error::Invalid("note"));
    }
    let kcal = kcal(tx, user, activity, minutes)?;
    let sql = "INSERT INTO workout_logs (user_id, activity_id, logged_at, duration_minutes, kcal_burned, note, at_time)
               VALUES (?, ?, ?, ?, ?, ?, ?)";
    let date = date.to_string();
    let params = params![
        user.get(),
        activity,
        date,
        minutes,
        kcal,
        note,
        some(at_time)
    ];
    insert(tx, sql, params)
}

pub fn update(
    tx: &Write<'_>,
    user: UserId,
    id: i64,
    activity: i64,
    minutes: i64,
    at_time: &str,
) -> Result<()> {
    let kcal = kcal(tx, user, activity, minutes)?;
    let sql = "UPDATE workout_logs SET activity_id = ?, duration_minutes = ?, kcal_burned = ?, at_time = ?
               WHERE id = ? AND user_id = ?";
    let params = params![activity, minutes, kcal, some(at_time), id, user.get()];
    found(exec(tx, sql, params)?, What::WorkoutLog)
}

pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM workout_logs WHERE id = ? AND user_id = ?";
    found(exec(tx, sql, [id, user.get()])?, What::WorkoutLog)
}

macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT wl.id, wl.activity_id, COALESCE(wa.code, ''), wa.name, wl.logged_at, wl.duration_minutes,
                    wl.kcal_burned, wl.note, COALESCE(wl.at_time, '')
             FROM workout_logs wl JOIN workout_activities wa ON wa.id = wl.activity_id ",
            $rest
        )
    };
}

fn workout_log(r: &Row<'_>) -> rusqlite::Result<WorkoutLog> {
    Ok(WorkoutLog {
        id: r.get(0)?,
        activity_id: r.get(1)?,
        code: r.get(2)?,
        name: r.get(3)?,
        date: day(r, 4)?,
        minutes: r.get(5)?,
        kcal: number(r, 6)?,
        note: r.get(7)?,
        at_time: r.get(8)?,
    })
}

pub fn get(c: &Connection, user: UserId, id: i64) -> Result<WorkoutLog> {
    let sql = select!("WHERE wl.id = ? AND wl.user_id = ?");
    let log = first(c, sql, [id, user.get()], workout_log)?;
    log.ok_or(Error::NotFound(What::WorkoutLog))
}

/// From `from` to `to`, both included, the last first.
pub fn range(c: &Connection, user: UserId, from: Date, to: Date) -> Result<Vec<WorkoutLog>> {
    let sql = select!(
        "WHERE wl.user_id = ? AND wl.logged_at BETWEEN ? AND ?
         ORDER BY wl.logged_at DESC, COALESCE(wl.at_time, '24:00') DESC, wl.id DESC"
    );
    let params = params![user.get(), from.to_string(), to.to_string()];
    all(c, sql, params, workout_log)
}

/// The kcal burned from `from` to `to`, both included.
pub fn kcal_burned(c: &Connection, user: UserId, from: Date, to: Date) -> Result<f64> {
    let sql = "SELECT COALESCE(SUM(kcal_burned), 0) FROM workout_logs WHERE user_id = ? AND logged_at BETWEEN ? AND ?";
    let params = params![user.get(), from.to_string(), to.to_string()];
    Ok(first(c, sql, params, |r| number(r, 0))?.unwrap_or(0.0))
}

/// The last different pairs of activity and duration.
pub fn recent(c: &Connection, user: UserId, limit: u32) -> Result<Vec<Recent>> {
    let sql = "SELECT wl.activity_id, COALESCE(wa.code, ''), wa.name, wl.duration_minutes
               FROM workout_logs wl JOIN workout_activities wa ON wa.id = wl.activity_id
               WHERE wl.user_id = ? GROUP BY wl.activity_id, wl.duration_minutes
               ORDER BY MAX(wl.logged_at) DESC, MAX(wl.id) DESC LIMIT ?";
    all(c, sql, params![user.get(), limit], |r| {
        Ok(Recent {
            activity_id: r.get(0)?,
            code: r.get(1)?,
            name: r.get(2)?,
            minutes: r.get(3)?,
        })
    })
}

/// Repeats the workouts of a day on another; returns how many. A day gets no more than 100
/// workouts this way: copies of copies would multiply without end.
pub fn copy_day(tx: &Write<'_>, user: UserId, from: Date, to: Date) -> Result<usize> {
    let sql = "INSERT INTO workout_logs (user_id, activity_id, logged_at, duration_minutes, kcal_burned, note, at_time)
               SELECT user_id, activity_id, ?1, duration_minutes, kcal_burned, note, at_time
               FROM workout_logs WHERE user_id = ?2 AND logged_at = ?3 ORDER BY id
               LIMIT max(0, 100 - (SELECT COUNT(*) FROM workout_logs WHERE user_id = ?2 AND logged_at = ?1))";
    exec(
        tx,
        sql,
        params![to.to_string(), user.get(), from.to_string()],
    )
}
