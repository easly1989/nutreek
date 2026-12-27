//! The Today page of the walking skeleton (P04a), read only. P12 puts the modules in its place.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use jiff::{ToSpan, civil::Date};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::Meal;
use nutreek_domain::progress::Targets;
use rusqlite::{Connection, OpenFlags, Transaction};

use crate::{Error, What, household, users, water, weeks, workout};

/// The fields of the account the page uses.
#[derive(Clone, Debug)]
pub struct User {
    pub display_name: String,
    /// "it", "en", or empty to follow the browser.
    pub locale: String,
    pub keep_awake: bool,
    pub targets: Targets,
    pub water_target_ml: i64,
    pub workouts_in_goal: bool,
}

#[derive(Clone, Debug)]
pub struct Workout {
    pub id: i64,
    /// The key of a built-in activity's translation; empty for the user's own.
    pub code: String,
    pub name: String,
    pub minutes: i64,
    /// "HH:MM", or empty.
    pub at_time: String,
}

/// Everything the page shows of one week, Monday first.
#[derive(Clone, Debug)]
pub struct Week {
    pub user: User,
    /// The row of the week, when the user has one.
    pub plan: Option<i64>,
    pub meals: [Vec<Meal>; 7],
    pub workouts: [Vec<Workout>; 7],
    pub workout_kcal: [f64; 7],
    pub water_ml: [i64; 7],
}

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, Error> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.ping()?;
        Ok(store)
    }

    /// Reads the file, so that a missing or foreign one is noticed.
    pub fn ping(&self) -> Result<(), Error> {
        self.with(|tx| Ok(tx.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?))
    }

    /// Runs `f` in a transaction: all its queries see the same state of the file.
    fn with<T>(&self, f: impl FnOnce(&Transaction<'_>) -> Result<T, Error>) -> Result<T, Error> {
        // A panic while reading leaves nothing half-written: the connection is still good.
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        f(&conn.transaction()?)
    }

    /// The week of `user` that starts on `monday`. Unlike Go it never creates the plan row: the week
    /// must be in the file.
    pub fn week(&self, user: UserId, monday: Date) -> Result<Week, Error> {
        self.with(|tx| {
            let week = week_page(tx, user, monday).map_err(|e| match e {
                Error::NotFound(What::User) => {
                    Error::NotInTheSkeleton("no user has the configured id")
                }
                e => e,
            })?;
            if !household::list(tx, user)?.is_empty() {
                return Err(Error::NotInTheSkeleton("a household is not shown yet"));
            }
            if week.meals.iter().all(Vec::is_empty) {
                return Err(Error::NotInTheSkeleton("no meals are planned in this week"));
            }
            Ok(week)
        })
    }
}

/// The week of `user` that starts on `monday`, for the week page. It creates nothing (DV-09).
pub fn week_page(c: &Connection, user: UserId, monday: Date) -> Result<Week, Error> {
    let account = users::get(c, user)?;
    let plan = weeks::find(c, user, monday)?.map(|week| week.id);
    let meals = match plan {
        Some(plan) => weeks::load(c, user, plan)?,
        None => Default::default(),
    };
    let mut week = Week {
        user: User {
            display_name: account.display_name,
            locale: account.locale,
            keep_awake: account.keep_awake,
            targets: account.profile.targets,
            water_target_ml: account.water_target_ml,
            workouts_in_goal: account.workouts_in_goal,
        },
        plan,
        meals,
        workouts: Default::default(),
        workout_kcal: [0.0; 7],
        water_ml: [0; 7],
    };
    for day in 0..7 {
        let date = monday.saturating_add((day as i64).days());
        let logs = workout::range(c, user, date, date)?.into_iter();
        week.workouts[day] = logs
            .map(|w| Workout {
                id: w.id,
                code: w.code,
                name: w.name,
                minutes: w.minutes,
                at_time: w.at_time,
            })
            .collect();
        week.workout_kcal[day] = workout::kcal_burned(c, user, date, date)?;
        week.water_ml[day] = water::total(c, user, date)?;
    }
    Ok(week)
}
