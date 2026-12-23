//! The SQLite file of the Go app, read only: the queries of the Today page (P04a).
#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use std::{fmt, path::Path};

use jiff::{ToSpan, civil::Date};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::{
    Food, Ingredient, Macros, Meal, MealItem, Recipe, RecipeRow, Unit,
};
use nutreek_domain::progress::Targets;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, Type, ValueRef};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, Transaction, params};

#[derive(Debug)]
pub enum Error {
    Db(rusqlite::Error),
    /// Data the walking skeleton does not show; Go would.
    NotInTheSkeleton(&'static str),
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Db(e) => write!(f, "database: {e}"),
            Self::NotInTheSkeleton(what) => f.write_str(what),
        }
    }
}

impl std::error::Error for Error {}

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
    pub meals: [Vec<Meal>; 7],
    pub workouts: [Vec<Workout>; 7],
    pub workout_kcal: [f64; 7],
    pub water_ml: [i64; 7],
}

/// A stored number. NaN and infinity are refused (DV-15).
struct Finite(f64);

impl FromSql for Finite {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let v = f64::column_result(value)?;
        if v.is_finite() {
            Ok(Self(v))
        } else {
            Err(FromSqlError::Other("not a finite number".into()))
        }
    }
}

fn number(row: &Row<'_>, i: usize) -> rusqlite::Result<f64> {
    Ok(row.get::<_, Finite>(i)?.0)
}

fn optional_number(row: &Row<'_>, i: usize) -> rusqlite::Result<Option<f64>> {
    Ok(row.get::<_, Option<Finite>>(i)?.map(|v| v.0))
}

/// The columns `ingredient` reads, in its order; the table is aliased `i`.
macro_rules! ingredient_columns {
    () => {
        "i.id, i.name, i.unit, i.kcal_per_100, i.protein_per_100, i.carbs_per_100, i.fat_per_100, i.unit_weight_g"
    };
}

fn ingredient(row: &Row<'_>, first: usize) -> rusqlite::Result<Ingredient> {
    let unit: String = row.get(first + 2)?;
    Ok(Ingredient {
        id: row.get(first)?,
        name: row.get(first + 1)?,
        unit: match unit.as_str() {
            "g" => Unit::Gram,
            "ml" => Unit::Milliliter,
            _ => {
                let e = format!("unknown unit {unit:?}").into();
                return Err(rusqlite::Error::FromSqlConversionFailure(
                    first + 2,
                    Type::Text,
                    e,
                ));
            }
        },
        per_100: Macros {
            kcal: number(row, first + 3)?,
            protein: number(row, first + 4)?,
            carbs: number(row, first + 5)?,
            fat: number(row, first + 6)?,
        },
        unit_weight_g: optional_number(row, first + 7)?,
    })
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

    /// The week of `user_id` that starts on `monday`. Unlike Go it never creates the plan row:
    /// the week must be in the file.
    pub fn week(&self, user_id: UserId, monday: Date) -> Result<Week, Error> {
        let user_id = user_id.get();
        self.with(|tx| {
            let user = user(tx, user_id)?;
            let household: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM household_people WHERE user_id = ?)",
                [user_id],
                |r| r.get(0),
            )?;
            if household {
                return Err(Error::NotInTheSkeleton("a household is not shown yet"));
            }
            let meals = meals(tx, user_id, monday)?;
            if meals.iter().all(Vec::is_empty) {
                return Err(Error::NotInTheSkeleton("no meals are planned in this week"));
            }
            let mut week = Week {
                user,
                meals,
                workouts: Default::default(),
                workout_kcal: [0.0; 7],
                water_ml: [0; 7],
            };
            for day in 0..7 {
                let date = monday.saturating_add((day as i64).days()).to_string();
                week.workouts[day] = workouts(tx, user_id, &date)?;
                week.workout_kcal[day] = tx.query_row(
                    "SELECT COALESCE(SUM(kcal_burned), 0) FROM workout_logs WHERE user_id = ? AND logged_at = ?",
                    params![user_id, date],
                    |r| number(r, 0),
                )?;
                week.water_ml[day] = tx.query_row(
                    "SELECT COALESCE(SUM(amount_ml), 0) FROM water_logs WHERE user_id = ? AND logged_at = ?",
                    params![user_id, date],
                    |r| r.get(0),
                )?;
            }
            Ok(week)
        })
    }
}

fn user(tx: &Transaction<'_>, id: i64) -> Result<User, Error> {
    tx.query_row(
        "SELECT display_name, locale, keep_awake, target_kcal, target_protein, target_carbs, target_fat,
                water_target_ml, workouts_in_goal
         FROM users WHERE id = ?",
        [id],
        |r| {
            Ok(User {
                display_name: r.get(0)?,
                locale: r.get(1)?,
                keep_awake: r.get(2)?,
                targets: Targets {
                    kcal: optional_number(r, 3)?,
                    protein: optional_number(r, 4)?,
                    carbs: optional_number(r, 5)?,
                    fat: optional_number(r, 6)?,
                },
                water_target_ml: r.get(7)?,
                workouts_in_goal: r.get(8)?,
            })
        },
    )
    .optional()?
    .ok_or(Error::NotInTheSkeleton("no user has the configured id"))
}

const MEAL_ITEMS: &str = concat!(
    "SELECT x.meal_id, x.id, x.quantity, x.quantity_unit = 'pz', x.owner_skip, x.recipe_id, ",
    ingredient_columns!(),
    " FROM meal_items x JOIN meals m ON m.id = x.meal_id
      LEFT JOIN ingredients i ON i.id = x.ingredient_id
      WHERE m.weekly_plan_id = ? ORDER BY x.meal_id, x.sort_order, x.id"
);

/// Cheats have no unit: grams or ml of an ingredient, servings of a recipe.
const CHEATS: &str = concat!(
    "SELECT x.meal_id, x.id, x.quantity, 0, 0, x.recipe_id, ",
    ingredient_columns!(),
    " FROM meal_cheat_items x JOIN meals m ON m.id = x.meal_id
      LEFT JOIN ingredients i ON i.id = x.ingredient_id
      WHERE m.weekly_plan_id = ? ORDER BY x.meal_id, x.sort_order, x.id"
);

fn meals(tx: &Transaction<'_>, user_id: i64, monday: Date) -> Result<[Vec<Meal>; 7], Error> {
    let mut days: [Vec<Meal>; 7] = Default::default();
    let plan: Option<i64> = tx
        .query_row(
            "SELECT id FROM weekly_plans WHERE user_id = ? AND week_start = ?",
            params![user_id, monday.to_string()],
            |r| r.get(0),
        )
        .optional()?;
    let Some(plan) = plan else { return Ok(days) };

    let mut items_of = items(tx, MEAL_ITEMS, plan)?;
    for item in items_of.values_mut().flatten() {
        if let Food::Recipe { customizations, .. } = &mut item.food {
            *customizations = custom_rows(tx, item.id)?;
        }
    }
    let mut cheats_of = items(tx, CHEATS, plan)?;

    let mut stmt = tx.prepare(
        "SELECT day_of_week, id, name, COALESCE(start_time, ''), COALESCE(end_time, ''), is_reminder, note
         FROM meals WHERE weekly_plan_id = ? AND day_of_week BETWEEN 0 AND 6
         ORDER BY day_of_week, (start_time IS NULL), start_time, sort_order, id",
    )?;
    let mut rows = stmt.query([plan])?;
    while let Some(r) = rows.next()? {
        let id = r.get(1)?;
        days[usize::from(r.get::<_, u8>(0)?)].push(Meal {
            id,
            name: r.get(2)?,
            start_time: r.get(3)?,
            end_time: r.get(4)?,
            is_reminder: r.get(5)?,
            note: r.get(6)?,
            items: items_of.remove(&id).unwrap_or_default(),
            cheats: cheats_of.remove(&id).unwrap_or_default(),
        });
    }
    Ok(days)
}

/// The rows of `sql` by meal, in order, with their recipes.
fn items(
    tx: &Transaction<'_>,
    sql: &str,
    plan: i64,
) -> rusqlite::Result<HashMap<i64, Vec<MealItem>>> {
    let mut out: HashMap<i64, Vec<MealItem>> = HashMap::new();
    let mut stmt = tx.prepare(sql)?;
    let mut rows = stmt.query([plan])?;
    while let Some(r) = rows.next()? {
        let food = match r.get(5)? {
            Some(id) => Food::Recipe {
                recipe: recipe(tx, id)?,
                customizations: None,
            },
            None => Food::Ingredient(ingredient(r, 6)?),
        };
        out.entry(r.get(0)?).or_default().push(MealItem {
            id: r.get(1)?,
            food,
            quantity: number(r, 2)?,
            pieces: r.get(3)?,
            owner_skip: r.get(4)?,
        });
    }
    Ok(out)
}

fn recipe(tx: &Transaction<'_>, id: i64) -> rusqlite::Result<Recipe> {
    let mut stmt = tx.prepare_cached(concat!(
        "SELECT ri.quantity, ri.quantity_unit = 'pz', ",
        ingredient_columns!(),
        " FROM recipe_ingredients ri JOIN ingredients i ON i.id = ri.ingredient_id
          WHERE ri.recipe_id = ? ORDER BY ri.sort_order, ri.id"
    ))?;
    let rows = stmt.query_map([id], |r| {
        Ok(RecipeRow {
            quantity: number(r, 0)?,
            pieces: r.get(1)?,
            ingredient: ingredient(r, 2)?,
        })
    })?;
    let rows = rows.collect::<Result<_, _>>()?;
    tx.prepare_cached("SELECT name, servings FROM recipes WHERE id = ?")?
        .query_row([id], |r| {
            Ok(Recipe {
                id,
                name: r.get(0)?,
                servings: r.get(1)?,
                rows,
            })
        })
}

/// The variations of a recipe row, `None` when it has none.
fn custom_rows(
    tx: &Transaction<'_>,
    item_id: i64,
) -> rusqlite::Result<Option<Vec<(Ingredient, f64)>>> {
    let mut stmt = tx.prepare_cached(concat!(
        "SELECT c.quantity, ",
        ingredient_columns!(),
        " FROM meal_item_customizations c JOIN ingredients i ON i.id = c.ingredient_id
          WHERE c.meal_item_id = ? ORDER BY c.sort_order, c.id"
    ))?;
    let rows = stmt.query_map([item_id], |r| Ok((ingredient(r, 1)?, number(r, 0)?)))?;
    let rows: Vec<_> = rows.collect::<Result<_, _>>()?;
    Ok((!rows.is_empty()).then_some(rows))
}

fn workouts(tx: &Transaction<'_>, user_id: i64, date: &str) -> rusqlite::Result<Vec<Workout>> {
    let mut stmt = tx.prepare_cached(
        "SELECT wl.id, COALESCE(wa.code, ''), wa.name, wl.duration_minutes, COALESCE(wl.at_time, '')
         FROM workout_logs wl JOIN workout_activities wa ON wa.id = wl.activity_id
         WHERE wl.user_id = ? AND wl.logged_at = ?
         ORDER BY COALESCE(wl.at_time, '24:00') DESC, wl.id DESC",
    )?;
    let rows = stmt.query_map(params![user_id, date], |r| {
        Ok(Workout {
            id: r.get(0)?,
            code: r.get(1)?,
            name: r.get(2)?,
            minutes: r.get(3)?,
            at_time: r.get(4)?,
        })
    })?;
    rows.collect()
}
