//! The categories each user sorts the ingredients in, and the allergens of an ingredient.

use std::collections::{HashMap, HashSet};

use nutreek_domain::id::UserId;
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::row::{all, exec, insert, json};
use crate::{Error, Result, What, Write};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub sort_order: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allergen {
    pub id: i64,
    /// The key of the translation.
    pub code: String,
    pub name: String,
}

fn category(r: &Row<'_>, first: usize) -> rusqlite::Result<Category> {
    Ok(Category {
        id: r.get(first)?,
        name: r.get(first + 1)?,
        sort_order: r.get(first + 2)?,
    })
}

fn allergen(r: &Row<'_>, first: usize) -> rusqlite::Result<Allergen> {
    Ok(Allergen {
        id: r.get(first)?,
        code: r.get(first + 1)?,
        name: r.get(first + 2)?,
    })
}

pub fn list(c: &Connection, user: UserId) -> Result<Vec<Category>> {
    let sql = "SELECT id, name, sort_order FROM ingredient_categories
               WHERE user_id = ? ORDER BY sort_order, name COLLATE NOCASE";
    all(c, sql, [user.get()], |r| category(r, 0))
}

/// As many as an account may have.
pub const MAX: usize = 200;

pub fn create(tx: &Write<'_>, user: UserId, name: &str) -> Result<i64> {
    if list(tx, user)?.len() >= MAX {
        return Err(Error::TooMany(What::Category));
    }
    let sql = "INSERT INTO ingredient_categories (user_id, name) VALUES (?, ?)";
    insert(tx, sql, params![user.get(), name]).map_err(|e| e.taken(What::Category))
}

pub fn delete(tx: &Write<'_>, user: UserId, id: i64) -> Result<()> {
    let sql = "DELETE FROM ingredient_categories WHERE id = ? AND user_id = ?";
    found(exec(tx, sql, [id, user.get()])?, What::Category)
}

/// Puts an ingredient in one of the user's categories, or in none. Other users see no change.
pub fn assign(tx: &Write<'_>, user: UserId, ingredient: i64, category: Option<i64>) -> Result<()> {
    let user = user.get();
    let Some(category) = category else {
        let sql = "DELETE FROM ingredient_user_categories WHERE user_id = ? AND ingredient_id = ?";
        exec(tx, sql, [user, ingredient])?;
        return Ok(());
    };
    let n = exec(
        tx,
        "INSERT INTO ingredient_user_categories (user_id, ingredient_id, category_id)
         SELECT ?1, ?2, id FROM ingredient_categories WHERE id = ?3 AND user_id = ?1
         ON CONFLICT (user_id, ingredient_id) DO UPDATE SET category_id = excluded.category_id",
        [user, ingredient, category],
    )?;
    found(n, What::Category)
}

/// The category the user gave each ingredient; those without one are absent.
pub fn of_ingredients(
    c: &Connection,
    user: UserId,
    ingredients: &[i64],
) -> Result<HashMap<i64, Category>> {
    let rows = all(
        c,
        "SELECT uc.ingredient_id, ic.id, ic.name, ic.sort_order
         FROM ingredient_user_categories uc JOIN ingredient_categories ic ON ic.id = uc.category_id
         WHERE uc.user_id = ? AND uc.ingredient_id IN (SELECT value FROM json_each(?))",
        params![user.get(), json(ingredients)],
        |r| Ok((r.get(0)?, category(r, 1)?)),
    )?;
    Ok(rows.into_iter().collect())
}

/// The ingredients the user put in a category of theirs; none in one of another.
pub fn ingredients_in(c: &Connection, user: UserId, category: i64) -> Result<HashSet<i64>> {
    let sql = "SELECT ingredient_id FROM ingredient_user_categories WHERE user_id = ? AND category_id = ?";
    let rows = all(c, sql, [user.get(), category], |r| r.get(0))?;
    Ok(rows.into_iter().collect())
}

/// The ingredients the user put in the category of this one, itself included.
pub fn same_category(c: &Connection, user: UserId, ingredient: i64) -> Result<HashSet<i64>> {
    let rows = all(
        c,
        "SELECT ingredient_id FROM ingredient_user_categories WHERE user_id = ?1 AND category_id =
         (SELECT category_id FROM ingredient_user_categories WHERE user_id = ?1 AND ingredient_id = ?2)",
        [user.get(), ingredient],
        |r| r.get(0),
    )?;
    Ok(rows.into_iter().collect())
}

pub fn allergens(c: &Connection) -> Result<Vec<Allergen>> {
    let sql = "SELECT id, COALESCE(code, ''), name FROM allergen_tags ORDER BY name";
    all(c, sql, [], |r| allergen(r, 0))
}

/// The allergens of each ingredient, by name; those without any are absent.
pub fn allergens_of(c: &Connection, ingredients: &[i64]) -> Result<HashMap<i64, Vec<Allergen>>> {
    let rows: Vec<(i64, Allergen)> = all(
        c,
        "SELECT ia.ingredient_id, at.id, COALESCE(at.code, ''), at.name
         FROM ingredient_allergens ia JOIN allergen_tags at ON at.id = ia.allergen_id
         WHERE ia.ingredient_id IN (SELECT value FROM json_each(?)) ORDER BY at.name",
        [json(ingredients)],
        |r| Ok((r.get(0)?, allergen(r, 1)?)),
    )?;
    let mut out: HashMap<i64, Vec<Allergen>> = HashMap::new();
    for (ingredient, allergen) in rows {
        out.entry(ingredient).or_default().push(allergen);
    }
    Ok(out)
}

pub fn with_allergen(c: &Connection, allergen: i64) -> Result<HashSet<i64>> {
    let sql = "SELECT ingredient_id FROM ingredient_allergens WHERE allergen_id = ?";
    Ok(all(c, sql, [allergen], |r| r.get(0))?.into_iter().collect())
}

/// Replaces the allergens of an ingredient. Those that do not exist are left out.
pub fn set_allergens(tx: &Write<'_>, ingredient: i64, allergens: &[i64]) -> Result<()> {
    let sql = "DELETE FROM ingredient_allergens WHERE ingredient_id = ?";
    exec(tx, sql, [ingredient])?;
    let sql = "INSERT INTO ingredient_allergens (ingredient_id, allergen_id)
               SELECT ?, id FROM allergen_tags WHERE id IN (SELECT value FROM json_each(?))";
    exec(tx, sql, params![ingredient, json(allergens)])?;
    Ok(())
}
