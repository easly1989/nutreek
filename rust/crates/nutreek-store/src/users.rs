//! The accounts.

use jiff::Timestamp;
use nutreek_domain::body::Sex;
use nutreek_domain::id::UserId;
use nutreek_domain::profile;
use nutreek_domain::progress::Targets;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::login_failures::{self, Counter};
use crate::row::{all, exec, first, insert, lower, opt_number, opt_time, time, value};
use crate::{Error, Result, What, Write, ingredients, password_resets, recipes};

#[derive(Clone)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub password_hash: String,
    pub display_name: String,
    pub created_at: Timestamp,
    pub is_coach: bool,
    pub profile: Profile,
    pub onboarding_completed_at: Option<Timestamp>,
    pub tour_dismissed_at: Option<Timestamp>,
    pub water_target_ml: i64,
    /// "it", "en", or empty to follow the browser.
    pub locale: String,
    pub keep_awake: bool,
    pub show_meal_times: bool,
    pub workouts_in_goal: bool,
    pub show_recipe_photos: bool,
}

/// What the profile page saves; `None` is not set.
#[derive(Clone, Debug, Default)]
pub struct Profile {
    pub weight_kg: Option<f64>,
    pub height_cm: Option<f64>,
    pub birth_year: Option<i64>,
    /// "M" or "F".
    pub sex: Option<String>,
    pub targets: Targets,
    /// As of the last save, for Go: read [`Profile::indices`].
    pub bmi: Option<f64>,
    pub bmr: Option<f64>,
    pub activity_level: Option<String>,
}

impl Profile {
    /// The body mass index and the metabolic rate at the age reached in `year` (DV-60).
    pub fn indices(&self, year: i64) -> Option<(f64, f64)> {
        let sex = self.sex.as_deref().and_then(Sex::parse);
        let (weight, height) = (self.weight_kg, self.height_cm);
        profile::indices(weight, height, self.birth_year, sex, year)
    }

    /// As the rules read a form; no goal of water.
    pub(crate) fn as_read(&self) -> profile::Profile {
        profile::Profile {
            weight_kg: self.weight_kg,
            height_cm: self.height_cm,
            birth_year: self.birth_year,
            sex: self.sex.as_deref().and_then(Sex::parse),
            activity: self.activity_level.clone(),
            water_ml: None,
            targets: self.targets,
            indices: self.bmi.zip(self.bmr),
        }
    }
}

/// The settings that are on or off.
#[derive(Clone, Copy, Debug)]
pub enum Setting {
    KeepAwake,
    ShowMealTimes,
    WorkoutsInGoal,
    ShowRecipePhotos,
}

macro_rules! select {
    ($rest:literal) => {
        concat!(
            "SELECT id, email, password_hash, display_name, created_at, role = 'coach', weight_kg, height_cm,
                    birth_year, sex, target_kcal, target_protein, target_carbs, target_fat, bmi, bmr,
                    activity_level, onboarding_completed_at, tour_dismissed_at, water_target_ml, locale,
                    keep_awake, show_meal_times, workouts_in_goal, show_recipe_photos FROM users ",
            $rest
        )
    };
}

fn user(r: &Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get(0)?,
        email: r.get(1)?,
        password_hash: r.get(2)?,
        display_name: r.get(3)?,
        created_at: time(r, 4)?,
        is_coach: r.get(5)?,
        profile: Profile {
            weight_kg: opt_number(r, 6)?,
            height_cm: opt_number(r, 7)?,
            birth_year: r.get(8)?,
            sex: r.get(9)?,
            targets: Targets {
                kcal: opt_number(r, 10)?,
                protein: opt_number(r, 11)?,
                carbs: opt_number(r, 12)?,
                fat: opt_number(r, 13)?,
            },
            bmi: opt_number(r, 14)?,
            bmr: opt_number(r, 15)?,
            activity_level: r.get(16)?,
        },
        onboarding_completed_at: opt_time(r, 17)?,
        tour_dismissed_at: opt_time(r, 18)?,
        water_target_ml: r.get(19)?,
        locale: r.get(20)?,
        keep_awake: r.get(21)?,
        show_meal_times: r.get(22)?,
        workouts_in_goal: r.get(23)?,
        show_recipe_photos: r.get(24)?,
    })
}

const NOT_FOUND: Error = Error::NotFound(What::User);

/// The form an address is saved and looked for in.
pub fn address(email: &str) -> String {
    lower(email.trim())
}

pub fn create(tx: &Write<'_>, email: &str, password_hash: &str, name: &str) -> Result<UserId> {
    // Not the id of an account that `delete` deleted (DV-80).
    let sql = "INSERT INTO users (id, email, password_hash, display_name)
               SELECT max(ifnull((SELECT max(id) FROM users), 0),
                          ifnull((SELECT max(id) FROM retired_user_ids), 0)) + 1, ?, ?, ?";
    let id = insert(tx, sql, [&address(email), password_hash, name])
        .map_err(|e| e.taken(What::Email))?;
    UserId::new(id).ok_or(NOT_FOUND)
}

pub fn by_email(c: &Connection, email: &str) -> Result<User> {
    first(c, select!("WHERE email = ?"), [address(email)], user)?.ok_or(NOT_FOUND)
}

pub fn get(c: &Connection, id: UserId) -> Result<User> {
    first(c, select!("WHERE id = ?"), [id.get()], user)?.ok_or(NOT_FOUND)
}

pub fn count(c: &Connection) -> Result<i64> {
    value(c, "SELECT count(*) FROM users", [])
}

/// Every account, the newest first: for the administrator.
pub fn list(c: &Connection) -> Result<Vec<User>> {
    all(c, select!("ORDER BY created_at DESC"), [], user)
}

/// `water_target_ml` is `None` in the forms that do not ask for it: the target stays.
pub fn update_profile(
    tx: &Write<'_>,
    id: UserId,
    p: &Profile,
    water_target_ml: Option<i64>,
) -> Result<()> {
    exec(
        tx,
        "UPDATE users SET weight_kg = ?, height_cm = ?, birth_year = ?, sex = ?, target_kcal = ?,
             target_protein = ?, target_carbs = ?, target_fat = ?, bmi = ?, bmr = ?, activity_level = ?,
             water_target_ml = COALESCE(?, water_target_ml) WHERE id = ?",
        params![
            p.weight_kg,
            p.height_cm,
            p.birth_year,
            p.sex,
            p.targets.kcal,
            p.targets.protein,
            p.targets.carbs,
            p.targets.fat,
            p.bmi,
            p.bmr,
            p.activity_level,
            water_target_ml.filter(|ml| *ml > 0),
            id.get()
        ],
    )?;
    Ok(())
}

/// Saves the form of the profile, as the rules read it.
pub fn save_profile(tx: &Write<'_>, id: UserId, p: &profile::Profile) -> Result<()> {
    let (bmi, bmr) = p.indices.unzip();
    let profile = Profile {
        weight_kg: p.weight_kg,
        height_cm: p.height_cm,
        birth_year: p.birth_year,
        sex: p.sex.map(|s| s.code().to_owned()),
        targets: p.targets,
        bmi,
        bmr,
        activity_level: p.activity.clone(),
    };
    update_profile(tx, id, &profile, p.water_ml)
}

pub fn set_coach(tx: &Write<'_>, id: UserId, coach: bool) -> Result<()> {
    let role = if coach { "coach" } else { "user" };
    set(tx, id, "UPDATE users SET role = ? WHERE id = ?", role)
}

/// The wrong tries with the old one are forgotten, and a link to choose another works no more (DV-83).
pub fn set_password(tx: &Write<'_>, id: UserId, hash: &str) -> Result<()> {
    let sql = "UPDATE users SET password_hash = ? WHERE id = ?";
    set(tx, id, sql, hash)?;
    password_resets::void(tx, id)?;
    login_failures::clear(tx, &Counter::email(&get(tx, id)?.email))
}

/// "" follows the browser.
pub fn set_locale(tx: &Write<'_>, id: UserId, locale: &str) -> Result<()> {
    set(tx, id, "UPDATE users SET locale = ? WHERE id = ?", locale)
}

pub fn set_setting(tx: &Write<'_>, id: UserId, setting: Setting, on: bool) -> Result<()> {
    let sql = match setting {
        Setting::KeepAwake => "UPDATE users SET keep_awake = ? WHERE id = ?",
        Setting::ShowMealTimes => "UPDATE users SET show_meal_times = ? WHERE id = ?",
        Setting::WorkoutsInGoal => "UPDATE users SET workouts_in_goal = ? WHERE id = ?",
        Setting::ShowRecipePhotos => "UPDATE users SET show_recipe_photos = ? WHERE id = ?",
    };
    set(tx, id, sql, on)
}

/// The setup of a new account is finished, or to do again.
pub fn set_onboarded(tx: &Write<'_>, id: UserId, done: bool) -> Result<()> {
    let sql =
        "UPDATE users SET onboarding_completed_at = iif(?, CURRENT_TIMESTAMP, NULL) WHERE id = ?";
    set(tx, id, sql, done)
}

/// The guided tour is closed, or to show again.
pub fn set_tour_dismissed(tx: &Write<'_>, id: UserId, dismissed: bool) -> Result<()> {
    let sql = "UPDATE users SET tour_dismissed_at = iif(?, CURRENT_TIMESTAMP, NULL) WHERE id = ?";
    set(tx, id, sql, dismissed)
}

pub(crate) fn set(
    tx: &Write<'_>,
    id: UserId,
    sql: &str,
    value: impl rusqlite::ToSql,
) -> Result<()> {
    found(exec(tx, sql, params![value, id.get()])?, What::User)
}

/// Deletes an account with all its data. What other accounts have is kept: each gets a copy of the
/// recipes its meals and plans use, and the ingredients they use stay in the catalog with no author.
pub fn delete(tx: &Write<'_>, id: UserId) -> Result<()> {
    if let Some(email) = first(
        tx,
        "SELECT email FROM users WHERE id = ?",
        [id.get()],
        |r| r.get::<_, String>(0),
    )? {
        login_failures::clear(tx, &Counter::email(&email))?;
    }
    let sql = "DELETE FROM user_sessions WHERE user_id = ?";
    exec(tx, sql, [id.get()])?;
    hand_over_recipes(tx, id.get())?;
    let made: Vec<(i64, bool)> = all(
        tx,
        "UPDATE ingredients SET created_by = NULL WHERE created_by = ? RETURNING id, source = 'local'",
        [id.get()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    // Before the user: were the recipes deleted first, the items of the plans would lose theirs,
    // which their CHECK refuses.
    let sql = "DELETE FROM nutritionist_plans WHERE user_id = ?";
    exec(tx, sql, [id.get()])?;
    // Go may have given an id again: it can be there already.
    let sql = "INSERT OR IGNORE INTO retired_user_ids (id) SELECT id FROM users WHERE id = ?";
    exec(tx, sql, [id.get()])?;
    exec(tx, "DELETE FROM users WHERE id = ?", [id.get()])?;
    // Now what still refers to the ingredients is of other accounts. The imported ones stay: they
    // are the catalog's, whoever imported them.
    let local = made.into_iter().filter(|(_, local)| *local);
    ingredients::delete_unused(tx, local.map(|(id, _)| id).collect())
}

/// Copies each recipe of `owner` to every other account that uses it, and points the meals and plans
/// of that account at its copy.
fn hand_over_recipes(tx: &Write<'_>, owner: i64) -> Result<()> {
    let uses: Vec<(i64, i64, String)> = all(
        tx,
        "SELECT wp.user_id, r.id, r.name FROM meal_items i
         JOIN recipes r ON r.id = i.recipe_id
         JOIN meals m ON m.id = i.meal_id
         JOIN weekly_plans wp ON wp.id = m.weekly_plan_id
         WHERE r.user_id = ?1 AND wp.user_id != ?1
         UNION
         SELECT wp.user_id, r.id, r.name FROM meal_cheat_items i
         JOIN recipes r ON r.id = i.recipe_id
         JOIN meals m ON m.id = i.meal_id
         JOIN weekly_plans wp ON wp.id = m.weekly_plan_id
         WHERE r.user_id = ?1 AND wp.user_id != ?1
         UNION
         SELECT np.user_id, r.id, r.name FROM nutritionist_meal_items i
         JOIN recipes r ON r.id = i.recipe_id
         JOIN nutritionist_meal_variations v ON v.id = i.variation_id
         JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
         JOIN nutritionist_plans np ON np.id = t.plan_id
         WHERE r.user_id = ?1 AND np.user_id != ?1
         ORDER BY 1, 2",
        [owner],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    for (user, recipe, name) in uses {
        let copy = recipes::copy_to(tx, recipe, user, &name)?;
        for sql in [
            "UPDATE meal_items SET recipe_id = ?1 WHERE recipe_id = ?2 AND meal_id IN
             (SELECT m.id FROM meals m JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE wp.user_id = ?3)",
            "UPDATE meal_cheat_items SET recipe_id = ?1 WHERE recipe_id = ?2 AND meal_id IN
             (SELECT m.id FROM meals m JOIN weekly_plans wp ON wp.id = m.weekly_plan_id WHERE wp.user_id = ?3)",
            "UPDATE nutritionist_meal_items SET recipe_id = ?1 WHERE recipe_id = ?2 AND variation_id IN
             (SELECT v.id FROM nutritionist_meal_variations v
              JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
              JOIN nutritionist_plans np ON np.id = t.plan_id WHERE np.user_id = ?3)",
        ] {
            exec(tx, sql, [copy, recipe, user])?;
        }
    }
    Ok(())
}
