//! The files a user takes away: a week as CSV, which can come back, and their data as JSON.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use jiff::civil::{Date, date};
use jiff::{Timestamp, ToSpan, tz::TimeZone};
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::MealItem;
use nutreek_domain::text::{lower, same_fold};
use nutreek_domain::{csv, number};
use rusqlite::{Connection, params};

use crate::row::{all, day, number, time};
use crate::{Constraint, Error, FoodId, Result, Write, ingredients, recipes, users, water, weeks};

/// Without accents, in every language: the import looks for them.
const DAYS: [&str; 7] = [
    "Lunedi",
    "Martedi",
    "Mercoledi",
    "Giovedi",
    "Venerdi",
    "Sabato",
    "Domenica",
];

// ---- a week as CSV ---------------------------------------------------------------------------------

/// The week of `date` as it was eaten: the cheats of a meal in place of its rows. With the times of
/// the meals, and the reminders, when the user sees them in the app.
pub fn week_csv(c: &Connection, user: UserId, date: Date) -> Result<String> {
    let with_times = users::get(c, user)?.show_meal_times;
    let mut header = vec![
        "giorno", "pasto", "tipo", "nome", "quantita", "unita", "kcal", "proteine", "carbs",
        "grassi",
    ];
    if with_times {
        header.push("ora");
    }
    let mut out = String::new();
    csv::write_row(&mut out, &header);
    let Some(week) = weeks::find(c, user, date)? else {
        return Ok(out);
    };
    let sql = "SELECT i.id, i.quantity_unit FROM meal_items i
               JOIN meals m ON m.id = i.meal_id WHERE m.weekly_plan_id = ?";
    let units: HashMap<i64, String> = all(c, sql, [week.id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .into_iter()
        .collect();
    let days = weeks::load(c, user, week.id)?;
    for (name, meals) in DAYS.iter().zip(&days) {
        for meal in meals {
            if meal.is_reminder {
                if with_times {
                    let time = meal.time_label();
                    let row = [
                        name,
                        &*meal.name,
                        "promemoria",
                        &meal.name,
                        "",
                        "",
                        "",
                        "",
                        "",
                        "",
                        &time,
                    ];
                    csv::write_row(&mut out, &row);
                }
                continue;
            }
            let planned = meal.cheats.is_empty();
            for item in if planned { &meal.items } else { &meal.cheats } {
                // A cheat has no unit.
                let unit = units.get(&item.id).filter(|_| planned);
                let mut row = csv_row(name, &meal.name, item, unit.map_or("", |u| u));
                if with_times {
                    row.push(meal.time_label());
                }
                csv::write_row(&mut out, &row);
            }
        }
    }
    Ok(out)
}

fn csv_row(day: &str, meal: &str, item: &MealItem, unit: &str) -> Vec<String> {
    let macros = item.macros();
    let (kind, unit) = if item.recipe().is_some() {
        ("ricetta", "porzioni")
    } else {
        ("ingrediente", unit)
    };
    let quantity = (item.quantity * 100.0).round() / 100.0;
    let mut row: Vec<String> = [day, meal, kind, item.name()].map(Into::into).into();
    row.extend([quantity.to_string(), unit.to_owned()]);
    let macros = [macros.kcal, macros.protein, macros.carbs, macros.fat];
    row.extend(macros.map(|v| format!("{v:.1}")));
    row
}

/// What an import did. The names are each there once, in the order of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Imported {
    pub count: usize,
    /// "lunedi/Pranzo".
    pub missing_meals: Vec<String>,
    pub missing_ingredients: Vec<String>,
}

/// The rows of a CSV to import, with the ingredients their names stand for.
#[derive(Debug)]
pub struct WeekFile {
    rows: Vec<FileRow>,
    ingredients: HashMap<String, i64>,
}

#[derive(Debug)]
struct FileRow {
    /// Its place in [`DAYS`].
    day: usize,
    meal: String,
    name: String,
    quantity: f64,
    unit: String,
}

/// Reads a CSV for [`import_week`], on a connection that reads: a search for each name takes long, and
/// must not keep the others from writing. The recipes and the rows that make no sense are skipped.
/// `None` when the text is not CSV.
pub fn read_week(c: &Connection, user: UserId, text: &str) -> Result<Option<WeekFile>> {
    let Some(lines) = csv::read(text) else {
        return Ok(None);
    };
    let rows: Vec<_> = lines.iter().skip(1).filter_map(|l| file_row(l)).collect();
    let mut ingredients = HashMap::new();
    let names: HashSet<&str> = rows.iter().map(|r| &*r.name).collect();
    for name in names {
        let found = ingredients::search(c, user, name, 5)?;
        if let Some(found) = found.iter().find(|i| same_fold(&i.food.name, name)) {
            ingredients.insert(name.to_owned(), found.food.id);
        }
    }
    Ok(Some(WeekFile { rows, ingredients }))
}

fn file_row(line: &[String]) -> Option<FileRow> {
    let [day, meal, kind, name, quantity, unit, ..] = line else {
        return None;
    };
    let day = lower(day.trim());
    let (meal, name) = (meal.trim(), name.trim());
    if kind.trim() != "ingrediente" || meal.is_empty() || name.is_empty() {
        return None;
    }
    Some(FileRow {
        day: DAYS.iter().position(|d| lower(d) == day)?,
        meal: meal.to_owned(),
        name: name.to_owned(),
        quantity: number::decimal(quantity.trim()).ok().filter(|q| *q > 0.0)?,
        unit: unit.trim().to_owned(),
    })
}

/// Adds the ingredients of a file to the meals of the week of `date` that have the same name.
pub fn import_week(tx: &Write<'_>, user: UserId, date: Date, file: &WeekFile) -> Result<Imported> {
    let days = match weeks::find(tx, user, date)? {
        Some(week) => weeks::load(tx, user, week.id)?,
        None => Default::default(),
    };
    let mut meals = HashMap::new();
    for (day, list) in days.iter().enumerate() {
        for meal in list.iter().filter(|m| !m.is_reminder) {
            meals.insert((day, lower(&meal.name)), meal.id);
        }
    }
    let mut out = Imported::default();
    let once = |list: &mut Vec<String>, name: String| {
        if !list.contains(&name) {
            list.push(name);
        }
    };
    for row in &file.rows {
        let Some(meal) = meals.get(&(row.day, lower(&row.meal))) else {
            let name = format!("{}/{}", lower(DAYS[row.day]), row.meal);
            once(&mut out.missing_meals, name);
            continue;
        };
        let Some(id) = file.ingredients.get(&row.name) else {
            once(&mut out.missing_ingredients, row.name.clone());
            continue;
        };
        let food = FoodId::Ingredient(*id);
        match weeks::add_item(tx, user, *meal, food, row.quantity, &row.unit) {
            Ok(_) => out.count += 1,
            // Deleted since the file was read.
            Err(Error::Constraint(Constraint::ForeignKey, _)) => {
                once(&mut out.missing_ingredients, row.name.clone());
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

// ---- all the data as JSON --------------------------------------------------------------------------

/// A string of JSON, with the characters escaped that Go escapes.
fn text(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\0'..'\x20' | '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn text_or_null(s: Option<&str>) -> String {
    s.map_or_else(|| "null".into(), text)
}

/// Go writes a list it never filled as `null`.
fn array(rows: &[String]) -> String {
    if rows.is_empty() {
        "null".into()
    } else {
        format!("[{}]", rows.join(","))
    }
}

/// A day as Go writes it: its midnight.
fn midnight(day: Date) -> String {
    format!("\"{day}T00:00:00Z\"")
}

/// The account, the weights, the water, the workouts and the recipes the user sees, as JSON.
pub fn user_json(c: &Connection, user: UserId, now: Timestamp) -> Result<String> {
    let id = user.get();
    let u = users::get(c, user)?;
    let mut profile = format!(
        r#""id":{id},"email":{},"display_name":{}"#,
        text(&u.email),
        text(&u.display_name)
    );
    for (name, value) in [
        ("weight_kg", u.profile.weight_kg),
        ("height_cm", u.profile.height_cm),
    ] {
        if let Some(value) = value.filter(|v| *v != 0.0) {
            let _ = write!(profile, r#","{name}":{value}"#);
        }
    }
    let _ = write!(profile, r#","created_at":"{}""#, u.created_at);

    let sql = "SELECT id, measured_at, weight_kg, note, created_at FROM weight_logs
               WHERE user_id = ? ORDER BY measured_at DESC LIMIT 10000";
    let weights = all(c, sql, [id], |r| {
        let note: Option<String> = r.get(3)?;
        Ok(format!(
            r#"{{"ID":{},"UserID":{id},"MeasuredAt":{},"WeightKg":{},"Note":{},"CreatedAt":"{}"}}"#,
            r.get::<_, i64>(0)?,
            midnight(day(r, 1)?),
            number(r, 2)?,
            text_or_null(note.as_deref()),
            time(r, 4)?
        ))
    })?;

    let from = date(2000, 1, 1);
    let to = now
        .to_zoned_datetime(TimeZone::UTC)
        .date()
        .saturating_add(1.year());
    let water: BTreeMap<_, _> = water::totals(c, user, from, to)?.into_iter().collect();
    let water: Vec<_> = water
        .iter()
        .map(|(day, ml)| format!(r#""{day}":{ml}"#))
        .collect();

    let sql = "SELECT wl.id, wl.activity_id, COALESCE(wa.code, ''), wa.name, wl.logged_at, wl.duration_minutes,
                      wl.kcal_burned, COALESCE(wl.at_time, ''), wl.note, wl.created_at
               FROM workout_logs wl JOIN workout_activities wa ON wa.id = wl.activity_id
               WHERE wl.user_id = ? AND wl.logged_at BETWEEN ? AND ?
               ORDER BY wl.logged_at DESC, COALESCE(wl.at_time, '24:00') DESC, wl.id DESC";
    let workouts = all(c, sql, params![id, from.to_string(), to.to_string()], |r| {
        let note: Option<String> = r.get(8)?;
        Ok(format!(
            r#"{{"ID":{},"UserID":{id},"ActivityID":{},"ActivityCode":{},"ActivityName":{},"LoggedAt":{},"DurationMinutes":{},"KcalBurned":{},"AtTime":{},"Note":{},"CreatedAt":"{}"}}"#,
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            text(&r.get::<_, String>(2)?),
            text(&r.get::<_, String>(3)?),
            midnight(day(r, 4)?),
            r.get::<_, i64>(5)?,
            number(r, 6)?,
            text(&r.get::<_, String>(7)?),
            text_or_null(note.as_deref()),
            time(r, 9)?
        ))
    })?;

    let recipes: Vec<_> = recipes::list(c, user)?
        .iter()
        .map(|r| {
            format!(
                r#"{{"ID":{},"UserID":{},"Name":{},"Description":{},"Servings":{},"IsPublic":{},"IsDraft":{},"CreatedAt":"{}","UpdatedAt":"{}"}}"#,
                r.id,
                r.user_id,
                text(&r.name),
                text_or_null(r.description.as_deref()),
                r.servings,
                r.is_public,
                r.is_draft,
                r.created_at,
                r.updated_at
            )
        })
        .collect();
    Ok(format!(
        r#"{{"exported_at":"{:.0}","user":{{{profile}}},"weight_logs":{},"water_logs":{{{}}},"workout_logs":{},"recipes":{}}}"#,
        now,
        array(&weights),
        water.join(","),
        array(&workouts),
        array(&recipes)
    ) + "\n")
}
