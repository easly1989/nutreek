//! The catalog of ingredients, shared by all the users of the installation. [`save`] checks who may
//! change one; [`update`] does not.
//!
//! The demo build narrows the catalog to a group of visitors; those conditions come with it (P13).

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use nutreek_domain::id::UserId;
use nutreek_domain::nutrition::{self, Macros, Unit};
use rusqlite::{Connection, Row, params};

use crate::error::found;
use crate::row::{
    all, exec, first, insert, json, like, lower, macros, opt_number, opt_time, stamp, time, unit,
    unit_text, value, words,
};
use crate::{Constraint, Error, Result, What, Write, categories};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    OpenFoodFacts,
    Local,
}

/// Per 100 g or ml, in grams.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Micros {
    pub fiber: Option<f64>,
    pub sugars: Option<f64>,
    pub saturated_fat: Option<f64>,
    pub sodium: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Ingredient {
    pub food: nutrition::Ingredient,
    pub source: Source,
    pub barcode: Option<String>,
    pub brand: Option<String>,
    pub created_by: Option<i64>,
    pub created_at: Timestamp,
    pub last_verified_at: Option<Timestamp>,
    pub superseded_by: Option<i64>,
    pub default_quantity: Option<f64>,
    pub micros: Micros,
    /// Nothing changed since the import from OpenFoodFacts.
    pub off_aligned: bool,
}

/// What a form can set.
#[derive(Clone, Debug)]
pub struct Values<'a> {
    pub name: &'a str,
    pub brand: Option<&'a str>,
    pub unit: Unit,
    pub per_100: Macros,
    pub unit_weight_g: Option<f64>,
    pub default_quantity: Option<f64>,
    pub micros: Micros,
}

/// The columns [`food`] reads, in its order; the table is aliased `i`.
macro_rules! food_columns {
    () => {
        "i.id, i.name, i.unit, i.kcal_per_100, i.protein_per_100, i.carbs_per_100, i.fat_per_100, i.unit_weight_g"
    };
}
pub(crate) use food_columns;

pub(crate) fn food(row: &Row<'_>, first: usize) -> rusqlite::Result<nutrition::Ingredient> {
    Ok(nutrition::Ingredient {
        id: row.get(first)?,
        name: row.get(first + 1)?,
        unit: unit(row, first + 2)?,
        per_100: macros(row, first + 3)?,
        unit_weight_g: opt_number(row, first + 7)?,
    })
}

/// The columns [`ingredient`] reads: those of [`food`] first.
macro_rules! columns {
    () => {
        concat!(
            $crate::ingredients::food_columns!(),
            ", i.source = 'openfoodfacts', i.off_barcode, i.brand, i.created_by, i.created_at,
               i.last_verified_at, i.superseded_by, i.default_quantity, i.fiber_per_100, i.sugars_per_100,
               i.saturated_fat_per_100, i.sodium_per_100, i.off_aligned"
        )
    };
}
pub(crate) use columns;

macro_rules! select {
    ($rest:literal) => {
        concat!("SELECT ", columns!(), " FROM ingredients i ", $rest)
    };
}

pub(crate) fn ingredient(r: &Row<'_>, first: usize) -> rusqlite::Result<Ingredient> {
    Ok(Ingredient {
        food: food(r, first)?,
        source: if r.get(first + 8)? {
            Source::OpenFoodFacts
        } else {
            Source::Local
        },
        barcode: r.get(first + 9)?,
        brand: r.get(first + 10)?,
        created_by: r.get(first + 11)?,
        created_at: time(r, first + 12)?,
        last_verified_at: opt_time(r, first + 13)?,
        superseded_by: r.get(first + 14)?,
        default_quantity: opt_number(r, first + 15)?,
        micros: Micros {
            fiber: opt_number(r, first + 16)?,
            sugars: opt_number(r, first + 17)?,
            saturated_fat: opt_number(r, first + 18)?,
            sodium: opt_number(r, first + 19)?,
        },
        off_aligned: r.get(first + 20)?,
    })
}

const NOT_FOUND: Error = Error::NotFound(What::Ingredient);

pub fn get(c: &Connection, id: i64) -> Result<Ingredient> {
    first(c, select!("WHERE i.id = ?"), [id], |r| ingredient(r, 0))?.ok_or(NOT_FOUND)
}

pub fn by_barcode(c: &Connection, barcode: &str) -> Result<Ingredient> {
    let sql = select!("WHERE i.off_barcode = ?");
    first(c, sql, [barcode.trim()], |r| ingredient(r, 0))?.ok_or(NOT_FOUND)
}

/// Fails for an ingredient that is gone, or that the reconciler replaced.
pub(crate) fn active(c: &Connection, id: i64) -> Result<()> {
    let sql = "SELECT 1 FROM ingredients WHERE id = ? AND superseded_by IS NULL";
    first(c, sql, [id], |_| Ok(()))?.ok_or(NOT_FOUND)
}

/// As many made by hand as an account may have (DV-193): the page of an ingredient lists those of all.
pub const MAX_LOCAL: i64 = 5000;

/// Adds an ingredient made by hand.
pub fn create_local(tx: &Write<'_>, author: UserId, v: &Values<'_>) -> Result<i64> {
    if count_local_by(tx, author)? >= MAX_LOCAL {
        return Err(Error::TooMany(What::Ingredient));
    }
    insert(
        tx,
        "INSERT INTO ingredients (source, name, brand, unit, kcal_per_100, protein_per_100,
             carbs_per_100, fat_per_100, created_by, unit_weight_g, default_quantity,
             fiber_per_100, sugars_per_100, saturated_fat_per_100, sodium_per_100)
         VALUES ('local', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            v.name.trim(),
            v.brand,
            unit_text(v.unit),
            v.per_100.kcal,
            v.per_100.protein,
            v.per_100.carbs,
            v.per_100.fat,
            author.get(),
            v.unit_weight_g,
            v.default_quantity,
            v.micros.fiber,
            v.micros.sugars,
            v.micros.saturated_fat,
            v.micros.sodium
        ],
    )
}

/// Adds a product of OpenFoodFacts, with its name and brand cleaned. The author is who imported it,
/// `None` for the reconciler.
pub fn create_off(
    tx: &Write<'_>,
    author: Option<UserId>,
    barcode: &str,
    v: &Values<'_>,
) -> Result<i64> {
    insert(
        tx,
        "INSERT INTO ingredients (source, off_barcode, name, brand, unit, kcal_per_100,
             protein_per_100, carbs_per_100, fat_per_100, created_by, unit_weight_g,
             default_quantity, last_verified_at, fiber_per_100, sugars_per_100,
             saturated_fat_per_100, sodium_per_100, off_aligned)
         VALUES ('openfoodfacts', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, CURRENT_TIMESTAMP, ?, ?, ?, ?, 1)",
        params![
            barcode.trim(),
            clean_name(v.name),
            v.brand.and_then(clean_brand),
            unit_text(v.unit),
            v.per_100.kcal,
            v.per_100.protein,
            v.per_100.carbs,
            v.per_100.fat,
            author.map(UserId::get),
            v.unit_weight_g,
            v.default_quantity,
            v.micros.fiber,
            v.micros.sugars,
            v.micros.saturated_fat,
            v.micros.sodium
        ],
    )
    .map_err(|e| e.taken(What::Barcode))
}

/// Changes an ingredient. When its weight per piece goes away, the rows counted in pieces become
/// grams of the old weight, so they keep their amount, also the one of each person.
pub fn update(tx: &Write<'_>, id: i64, v: &Values<'_>) -> Result<()> {
    if v.unit_weight_g.is_none_or(|w| w <= 0.0) {
        for sql in [
            "UPDATE recipe_ingredients SET quantity_unit = ?1,
                 quantity = quantity * (SELECT unit_weight_g FROM ingredients WHERE id = ?2)
             WHERE ingredient_id = ?2 AND quantity_unit = 'pz'
               AND (SELECT unit_weight_g FROM ingredients WHERE id = ?2) > 0",
            // Before the rows they are of, which say the unit (DV-49).
            "UPDATE household_item_quantities SET
                 quantity = quantity * (SELECT unit_weight_g FROM ingredients WHERE id = ?2)
             WHERE meal_item_id IN (SELECT id FROM meal_items WHERE ingredient_id = ?2 AND quantity_unit = 'pz')
               AND (SELECT unit_weight_g FROM ingredients WHERE id = ?2) > 0",
            "UPDATE meal_items SET quantity_unit = ?1,
                 quantity = quantity * (SELECT unit_weight_g FROM ingredients WHERE id = ?2)
             WHERE ingredient_id = ?2 AND quantity_unit = 'pz'
               AND (SELECT unit_weight_g FROM ingredients WHERE id = ?2) > 0",
            "UPDATE nutritionist_meal_items SET quantity_unit = ?1,
                 quantity = quantity * (SELECT unit_weight_g FROM ingredients WHERE id = ?2)
             WHERE ingredient_id = ?2 AND quantity_unit = 'pz'
               AND (SELECT unit_weight_g FROM ingredients WHERE id = ?2) > 0",
        ] {
            exec(tx, sql, params![unit_text(v.unit), id])?;
        }
    }
    // `off_aligned` stays only when nothing OpenFoodFacts gave changes; the right-hand sides read
    // the row as it was. A form shows rounded numbers, hence the tolerance.
    exec(
        tx,
        "UPDATE ingredients SET
             off_aligned = off_aligned = 1 AND name = ?2 AND coalesce(brand, '') = coalesce(?3, '') AND unit = ?4
                 AND abs(kcal_per_100 - ?5) < 0.01 AND abs(protein_per_100 - ?6) < 0.01
                 AND abs(carbs_per_100 - ?7) < 0.01 AND abs(fat_per_100 - ?8) < 0.01
                 AND coalesce(abs(unit_weight_g - ?9) < 0.01, unit_weight_g IS ?9)
                 AND coalesce(abs(fiber_per_100 - ?11) < 0.0005, fiber_per_100 IS ?11)
                 AND coalesce(abs(sugars_per_100 - ?12) < 0.0005, sugars_per_100 IS ?12)
                 AND coalesce(abs(saturated_fat_per_100 - ?13) < 0.0005, saturated_fat_per_100 IS ?13)
                 AND coalesce(abs(sodium_per_100 - ?14) < 0.0005, sodium_per_100 IS ?14),
             name = ?2, brand = ?3, unit = ?4, kcal_per_100 = ?5, protein_per_100 = ?6,
             carbs_per_100 = ?7, fat_per_100 = ?8, unit_weight_g = ?9, default_quantity = ?10,
             fiber_per_100 = ?11, sugars_per_100 = ?12, saturated_fat_per_100 = ?13, sodium_per_100 = ?14
         WHERE id = ?1",
        params![
            id,
            v.name.trim(),
            v.brand,
            unit_text(v.unit),
            v.per_100.kcal,
            v.per_100.protein,
            v.per_100.carbs,
            v.per_100.fat,
            v.unit_weight_g,
            v.default_quantity,
            v.micros.fiber,
            v.micros.sugars,
            v.micros.saturated_fat,
            v.micros.sodium
        ],
    )?;
    Ok(())
}

pub fn count_local_by(c: &Connection, author: UserId) -> Result<i64> {
    let sql = "SELECT count(*) FROM ingredients WHERE created_by = ? AND source = 'local'";
    value(c, sql, [author.get()])
}

/// Ties a barcode OpenFoodFacts does not know to an ingredient made by hand.
pub fn set_local_barcode(tx: &Write<'_>, id: i64, barcode: &str) -> Result<()> {
    let sql = "UPDATE ingredients SET off_barcode = ? WHERE id = ? AND source = 'local'";
    let n = exec(tx, sql, params![barcode.trim(), id]).map_err(|e| e.taken(What::Barcode))?;
    found(n, What::Ingredient)
}

/// Who owns the installation, as far as a user needs to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The settings name nobody.
    Unset,
    User,
    Another,
}

/// Whether the user may change an ingredient: its author and the owner of the installation. One with
/// no author is everybody's when there is no owner.
pub fn can_edit(author: Option<i64>, user: UserId, owner: Owner) -> bool {
    match (owner, author) {
        (Owner::User, _) => true,
        (_, Some(author)) => author == user.get(),
        (_, None) => owner == Owner::Unset,
    }
}

/// Adds an ingredient made by hand, in a category of the user's and with its allergens.
pub fn create(
    tx: &Write<'_>,
    user: UserId,
    v: &Values<'_>,
    category: Option<i64>,
    allergens: &[i64],
) -> Result<i64> {
    let id = create_local(tx, user, v)?;
    categories::assign(tx, user, id, category)?;
    categories::set_allergens(tx, id, allergens)?;
    Ok(id)
}

/// Saves the form of an ingredient. For who may not change it, only their category: false then.
pub fn save(
    tx: &Write<'_>,
    user: UserId,
    owner: Owner,
    id: i64,
    v: &Values<'_>,
    category: Option<i64>,
    allergens: &[i64],
) -> Result<bool> {
    let may = can_edit(get(tx, id)?.created_by, user, owner);
    if may {
        update(tx, id, v)?;
        categories::set_allergens(tx, id, allergens)?;
    }
    categories::assign(tx, user, id, category)?;
    Ok(may)
}

/// The rows [`move_uses`] changed, and those it left because a piece weighs something else.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MovedUses {
    pub moved: usize,
    pub skipped: usize,
}

/// Puts `to` in place of `from` in everything of the user: weeks, recipes, nutrition plans. The two
/// must have the same unit. The ingredient stays.
pub fn move_uses(tx: &Write<'_>, user: UserId, from: i64, to: i64) -> Result<MovedUses> {
    let (from, to) = (get(tx, from)?.food, get(tx, to)?.food);
    if from.id == to.id || from.unit != to.unit {
        return Err(Error::Invalid("ingredient"));
    }
    const MEALS: &str = "meal_id IN (SELECT m.id FROM meals m
        JOIN weekly_plans p ON p.id = m.weekly_plan_id WHERE p.user_id = ?2)";
    // The table, its rows of the user, and whether they have a unit.
    let tables = [
        ("meal_items", MEALS, true),
        ("meal_cheat_items", MEALS, false),
        (
            "recipe_ingredients",
            "recipe_id IN (SELECT id FROM recipes WHERE user_id = ?2)",
            true,
        ),
        (
            "nutritionist_meal_items",
            "variation_id IN (SELECT v.id FROM nutritionist_meal_variations v
                JOIN nutritionist_meal_types t ON t.id = v.meal_type_id
                JOIN nutritionist_plans np ON np.id = t.plan_id WHERE np.user_id = ?2)",
            true,
        ),
        (
            "meal_item_customizations",
            "meal_item_id IN (SELECT i.id FROM meal_items i JOIN meals m ON m.id = i.meal_id
                JOIN weekly_plans p ON p.id = m.weekly_plan_id WHERE p.user_id = ?2)",
            false,
        ),
    ];
    let same_piece = from.piece_weight() == to.piece_weight();
    let mut out = MovedUses::default();
    for (table, own, has_unit) in tables {
        let mut rows = format!("ingredient_id = ?1 AND {own}");
        if has_unit && !same_piece {
            let sql = format!("SELECT count(*) FROM {table} WHERE {rows} AND quantity_unit = 'pz'");
            let skipped: i64 = value(tx, &sql, [from.id, user.get()])?;
            out.skipped += usize::try_from(skipped).unwrap_or_default();
            rows += " AND quantity_unit <> 'pz'";
        }
        // A row of variations that has `to` already stays as it is.
        let sql = format!("UPDATE OR IGNORE {table} SET ingredient_id = ?3 WHERE {rows}");
        out.moved += exec(tx, &sql, [from.id, user.get(), to.id])?;
    }
    Ok(out)
}

/// The words of a search, in lower case, at most eight. A text with no letters or digits counts
/// as one word.
fn search_words(q: &str) -> Vec<String> {
    let q = lower(q);
    let mut words: Vec<_> = words(&q).map(str::to_owned).collect();
    if words.is_empty() && !q.trim().is_empty() {
        words.push(q.trim().to_owned());
    }
    words.truncate(8);
    words
}

/// The ingredients in use that match every word of `q` in their name, brand or the category the
/// user gave them. First the one with that very name; then those of the user's weeks and recipes,
/// the most used and most recent first; then the other handmade ones, then the imports, by name.
pub fn search(c: &Connection, user: UserId, q: &str, limit: usize) -> Result<Vec<Ingredient>> {
    search_in(c, user, q, limit, None)
}

/// The same among the ingredients of `only`, when it is given.
pub fn search_in(
    c: &Connection,
    user: UserId,
    q: &str,
    limit: usize,
    only: Option<&[i64]>,
) -> Result<Vec<Ingredient>> {
    let limit = if (1..=100).contains(&limit) {
        limit
    } else {
        20
    };
    let mut sql = select!(
        r"LEFT JOIN (
              SELECT ingredient_id AS used_id, COUNT(*) AS uses, MAX(used_at) AS last_used FROM (
                  SELECT mi.ingredient_id, p.week_start AS used_at
                  FROM meal_items mi
                  JOIN meals m ON m.id = mi.meal_id
                  JOIN weekly_plans p ON p.id = m.weekly_plan_id
                  WHERE p.user_id = ?1 AND mi.ingredient_id IS NOT NULL
                  UNION ALL
                  SELECT ri.ingredient_id, date(rc.updated_at)
                  FROM recipe_ingredients ri
                  JOIN recipes rc ON rc.id = ri.recipe_id
                  WHERE rc.user_id = ?1
              ) GROUP BY ingredient_id
          ) u ON u.used_id = i.id
          WHERE i.superseded_by IS NULL
              AND (?4 IS NULL OR i.id IN (SELECT value FROM json_each(?4)))"
    )
    .to_owned();
    let mut args: Vec<rusqlite::types::Value> = vec![
        user.get().into(),
        lower(q.trim()).into(),
        (limit as i64).into(),
        only.map(json).into(),
    ];
    for word in search_words(q) {
        args.push(format!("%{}%", like(&word)).into());
        let n = args.len();
        sql += &format!(
            r" AND (lower(i.name) LIKE ?{n} ESCAPE '\' OR lower(coalesce(i.brand, '')) LIKE ?{n} ESCAPE '\'
                OR EXISTS (SELECT 1 FROM ingredient_user_categories uc JOIN ingredient_categories c ON c.id = uc.category_id
                           WHERE uc.ingredient_id = i.id AND uc.user_id = ?1 AND lower(c.name) LIKE ?{n} ESCAPE '\'))"
        );
    }
    sql += " ORDER BY (lower(i.name) = ?2) DESC, (u.uses IS NOT NULL) DESC, u.uses DESC, u.last_used DESC,
                 (i.source = 'openfoodfacts') ASC, i.name COLLATE NOCASE LIMIT ?3";
    all(c, &sql, rusqlite::params_from_iter(args), |r| {
        ingredient(r, 0)
    })
}

/// Which of the barcodes an ingredient in use already has.
pub fn known_barcodes(c: &Connection, codes: &[String]) -> Result<HashSet<String>> {
    let sql = "SELECT 1 FROM ingredients WHERE off_barcode = ? AND superseded_by IS NULL";
    let mut out = HashSet::new();
    for code in codes {
        if first(c, sql, [code], |_| Ok(()))?.is_some() {
            out.insert(code.clone());
        }
    }
    Ok(out)
}

/// Every ingredient in use, by name.
pub fn list(c: &Connection) -> Result<Vec<Ingredient>> {
    let sql = select!("WHERE i.superseded_by IS NULL ORDER BY i.name COLLATE NOCASE");
    all(c, sql, [], |r| ingredient(r, 0))
}

/// Handmade ingredients nobody compared with OpenFoodFacts after `since`. One with a barcode is
/// handmade on purpose.
pub fn to_reconcile(c: &Connection, limit: usize, since: Timestamp) -> Result<Vec<Ingredient>> {
    let limit = if (1..=500).contains(&limit) {
        limit
    } else {
        50
    };
    let sql = select!(
        "WHERE i.source = 'local' AND i.superseded_by IS NULL AND i.off_barcode IS NULL
           AND (i.last_verified_at IS NULL OR i.last_verified_at < ?)
         ORDER BY i.last_verified_at IS NOT NULL, i.last_verified_at, i.id LIMIT ?"
    );
    all(c, sql, params![stamp(since), limit as i64], |r| {
        ingredient(r, 0)
    })
}

/// Replaces a handmade ingredient with `by` in the lists; its uses stay.
pub fn supersede(tx: &Write<'_>, local: i64, by: i64) -> Result<()> {
    let sql = "UPDATE ingredients SET superseded_by = ?, last_verified_at = CURRENT_TIMESTAMP
               WHERE id = ? AND source = 'local'";
    found(exec(tx, sql, [by, local])?, What::Ingredient)
}

pub fn touch_verified(tx: &Write<'_>, id: i64) -> Result<()> {
    let sql = "UPDATE ingredients SET last_verified_at = CURRENT_TIMESTAMP WHERE id = ?";
    found(exec(tx, sql, [id])?, What::Ingredient)
}

/// Deletes those of `ids` that nothing refers to. A foreign key refuses the ones in use; the
/// references that would go or be cleared with the ingredient refuse nothing, so they are asked
/// about. The passes repeat for the ones that only an ingredient deleted before referred to.
pub fn delete_unused(tx: &Write<'_>, mut ids: Vec<i64>) -> Result<()> {
    loop {
        let before = ids.len();
        let mut kept = Vec::new();
        for id in ids {
            let deleted = exec(
                tx,
                "DELETE FROM ingredients WHERE id = ?1
                 AND NOT EXISTS (SELECT 1 FROM nutritionist_meal_items WHERE ingredient_id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM ingredient_user_categories WHERE ingredient_id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM ingredient_store_products WHERE ingredient_id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM shopping_list_shares WHERE ingredient_id = ?1)
                 AND NOT EXISTS (SELECT 1 FROM shopping_list_merges WHERE from_ingredient_id = ?1 OR to_ingredient_id = ?1)",
                [id],
            );
            match deleted {
                Ok(0) | Err(Error::Constraint(Constraint::ForeignKey, _)) => kept.push(id),
                Ok(_) => {
                    // Lists name an ingredient as text too, and SQLite may give the id to the next.
                    let key = format!("i{id}");
                    exec(
                        tx,
                        "DELETE FROM shopping_list_order WHERE row_key = ?",
                        [&key],
                    )?;
                    let sql =
                        "DELETE FROM shopping_similar_dismissed WHERE key_a = ?1 OR key_b = ?1";
                    exec(tx, sql, [&key])?;
                }
                Err(e) => return Err(e),
            }
        }
        if kept.len() == before {
            return Ok(());
        }
        ids = kept;
    }
}

/// The unit a quantity is kept in: pieces only of an ingredient with a weight per piece, ml as
/// given, anything else grams.
pub fn stored_unit(c: &Connection, unit: &str, ingredient: i64) -> Result<&'static str> {
    if unit == "ml" {
        return Ok("ml");
    }
    let sql = "SELECT 1 FROM ingredients WHERE id = ? AND unit_weight_g > 0";
    if unit == "pz" && first(c, sql, [ingredient], |_| Ok(()))?.is_some() {
        return Ok("pz");
    }
    Ok("g")
}

/// How many rows of the user's weeks use each ingredient.
pub fn uses_in_weeks(c: &Connection, user: UserId, ids: &[i64]) -> Result<HashMap<i64, i64>> {
    let rows = all(
        c,
        "SELECT mi.ingredient_id, COUNT(*) FROM meal_items mi
         JOIN meals m ON m.id = mi.meal_id
         JOIN weekly_plans p ON p.id = m.weekly_plan_id
         WHERE p.user_id = ? AND mi.ingredient_id IN (SELECT value FROM json_each(?))
         GROUP BY mi.ingredient_id",
        params![user.get(), json(ids)],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(rows.into_iter().collect())
}

/// The name an imported product gets: single spaces, no punctuation at the end, not all in
/// capitals, a capital first, at most 200 letters.
fn clean_name(name: &str) -> String {
    let mut name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    name.truncate(name.trim_end_matches([' ', ',', ';', ':', '-', '.']).len());
    let letters = name.chars().filter(|c| c.is_alphabetic()).count();
    if letters >= 4 && !name.chars().any(char::is_lowercase) {
        name = lower(&name);
    }
    let mut chars = name.chars();
    let start = chars.next().map(|c| {
        let mut upper = c.to_uppercase();
        // Go keeps a letter whose capital is more than one letter.
        if upper.len() == 1 {
            upper.next().unwrap_or(c)
        } else {
            c
        }
    });
    start.into_iter().chain(chars).take(200).collect()
}

/// The first of the brands of a product, `None` when there is none.
fn clean_brand(brand: &str) -> Option<String> {
    let first = brand.split(',').next().unwrap_or_default();
    let brand = first.split_whitespace().collect::<Vec<_>>().join(" ");
    (!brand.is_empty()).then_some(brand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_names_are_cleaned_as_go_does() {
        for (name, want) in [
            ("  YOGURT   GRECO 0% ,", "Yogurt greco 0%"),
            ("BIO", "BIO"),
            ("caffè macinato...", "Caffè macinato"),
            ("Pane di Segale", "Pane di Segale"),
            ("ÉCLAIR", "Éclair"),
            ("ßeta", "ßeta"),
            (" - ", ""),
        ] {
            assert_eq!(clean_name(name), want);
        }
        assert_eq!(clean_name(&"è".repeat(300)).chars().count(), 200);
        assert_eq!(
            clean_brand("  Fage  Italia, Fage").as_deref(),
            Some("Fage Italia")
        );
        assert_eq!(clean_brand(" , Fage"), None);
    }
}
